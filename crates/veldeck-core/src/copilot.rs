use serde::{Deserialize, Serialize};

use crate::models::{HostMetricsDto, Node};

#[derive(Debug, Clone, Deserialize)]
pub struct CopilotDiagnoseRequest {
    pub prompt: String,
    pub target_file: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CopilotFinding {
    pub severity: &'static str, // "info" | "warn" | "critical"
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CopilotProposal {
    pub title: String,
    pub target_path: String,
    pub expected_sha256: String,
    pub proposed_content: String,
    pub unified_diff: String,
    pub requires_mode: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct CopilotDiagnoseResponse {
    pub mode: &'static str, // "diagnostic_readonly"
    pub engine: String,
    pub summary: String,
    pub findings: Vec<CopilotFinding>,
    pub proposals: Vec<CopilotProposal>,
}

/// Strictly read-only diagnostic engine running exclusively inside the control plane.
/// Produces evidence-backed findings and unified diff proposals that ALWAYS require
/// explicit human approval before any mutation is applied.
pub fn run_readonly_diagnosis(
    node: &Node,
    metrics: Option<&HostMetricsDto>,
    file_context: Option<(&str, &str, &str)>, // (path, content, sha256)
    prompt: &str,
) -> CopilotDiagnoseResponse {
    let mut findings = Vec::new();
    let mut proposals = Vec::new();

    if let Some(m) = metrics {
        if m.memory_total_bytes > 0 {
            let mem_pct = (m.memory_used_bytes as f64 / m.memory_total_bytes as f64) * 100.0;
            if mem_pct >= 85.0 {
                findings.push(CopilotFinding {
                    severity: "critical",
                    title: format!("High memory pressure ({mem_pct:.1}%)"),
                    detail: "Host memory usage exceeds 85%. Consider adding container memory limits (deploy.resources.limits.memory) or enabling zram/swap.".into(),
                });
            } else {
                findings.push(CopilotFinding {
                    severity: "info",
                    title: format!("Memory headroom healthy ({mem_pct:.1}% used)"),
                    detail: format!(
                        "Swap usage: {} MiB / {} MiB.",
                        m.swap_used_bytes / (1024 * 1024),
                        m.swap_total_bytes / (1024 * 1024)
                    ),
                });
            }
        }

        if m.cpu_usage_percent >= 85.0 {
            findings.push(CopilotFinding {
                severity: "warn",
                title: format!("Elevated CPU utilization ({:.1}%)", m.cpu_usage_percent),
                detail: format!(
                    "Load averages: {:.2} / {:.2} / {:.2}.",
                    m.load_avg_1m, m.load_avg_5m, m.load_avg_15m
                ),
            });
        }

        for d in &m.disks {
            if d.total_bytes > 0 {
                let pct = (d.used_bytes as f64 / d.total_bytes as f64) * 100.0;
                if pct >= 85.0 {
                    findings.push(CopilotFinding {
                        severity: "critical",
                        title: format!("Filesystem '{}' is {pct:.1}% full", d.mount_point),
                        detail: "Prune unused container images (`docker image prune`) or rotate logs before writes fail.".into(),
                    });
                }
            }
        }
    } else {
        findings.push(CopilotFinding {
            severity: "warn",
            title: "Live telemetry unavailable".into(),
            detail: format!("Node '{}' is currently '{}'.", node.name, node.status),
        });
    }

    if let Some((path, content, sha256)) = file_context {
        let lower_path = path.to_ascii_lowercase();
        if lower_path.ends_with(".yaml") || lower_path.ends_with(".yml") {
            analyze_compose_file(path, content, sha256, &mut findings, &mut proposals);
        } else if lower_path.contains("caddyfile") {
            analyze_caddyfile(path, content, sha256, &mut findings, &mut proposals);
        } else {
            findings.push(CopilotFinding {
                severity: "info",
                title: format!("Inspected {path} ({} bytes)", content.len()),
                detail: format!("Current SHA-256: {}", &sha256[..sha256.len().min(12)]),
            });
        }
    }

    if findings.is_empty() {
        findings.push(CopilotFinding {
            severity: "info",
            title: "No anomalies detected".into(),
            detail: format!("Read-only inspection completed for node '{}'.", node.name),
        });
    }

    let summary = format!(
        "Read-only diagnosis for '{}' (mode: {}) regarding \"{}\": {} finding(s), {} proposed diff(s) awaiting operator approval.",
        node.name,
        node.capability_mode,
        prompt.trim(),
        findings.len(),
        proposals.len()
    );

    CopilotDiagnoseResponse {
        mode: "diagnostic_readonly",
        engine: "veldeck-heuristic-v1".into(),
        summary,
        findings,
        proposals,
    }
}

fn analyze_compose_file(
    path: &str,
    content: &str,
    sha256: &str,
    findings: &mut Vec<CopilotFinding>,
    proposals: &mut Vec<CopilotProposal>,
) {
    let mut needs_hardening = false;
    let mut hardened_lines: Vec<String> = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("privileged: true") {
            findings.push(CopilotFinding {
                severity: "critical",
                title: "Privileged container detected".into(),
                detail: "Running with `privileged: true` grants root-equivalent host access and is blocked in container capability mode.".into(),
            });
            hardened_lines.push(line.replace("true", "false"));
            needs_hardening = true;
            continue;
        }
        if trimmed.contains("/var/run/docker.sock") {
            findings.push(CopilotFinding {
                severity: "critical",
                title: "Raw Docker socket mount detected".into(),
                detail: "Mounting `/var/run/docker.sock` gives the container root-equivalent control over the host. Use a scoped socket proxy instead.".into(),
            });
        }
        if trimmed.starts_with("image:") && trimmed.ends_with(":latest") {
            findings.push(CopilotFinding {
                severity: "warn",
                title: "Unpinned ':latest' container image tag".into(),
                detail: format!(
                    "Pin `{trimmed}` to a specific version tag for reproducible rollbacks."
                ),
            });
        }
        hardened_lines.push(line.to_string());
    }

    if !content.contains("restart:") && content.contains("services:") {
        findings.push(CopilotFinding {
            severity: "warn",
            title: "Missing restart policy".into(),
            detail: "Adding `restart: unless-stopped` ensures services recover automatically after host reboots.".into(),
        });
    }

    if needs_hardening {
        let mut proposed = hardened_lines.join("\n");
        if content.ends_with('\n') {
            proposed.push('\n');
        }
        proposals.push(CopilotProposal {
            title: "Disable privileged container mode".into(),
            target_path: path.to_string(),
            expected_sha256: sha256.to_string(),
            unified_diff: build_unified_diff(path, content, &proposed),
            proposed_content: proposed,
            requires_mode: "container",
        });
    }
}

fn analyze_caddyfile(
    path: &str,
    content: &str,
    sha256: &str,
    findings: &mut Vec<CopilotFinding>,
    proposals: &mut Vec<CopilotProposal>,
) {
    if !content.contains("encode ") {
        findings.push(CopilotFinding {
            severity: "info",
            title: "HTTP compression not enabled".into(),
            detail: "Adding `encode zstd gzip` reduces bandwidth on proxied web responses.".into(),
        });
    }

    // Suggest adding security headers if a reverse_proxy block exists without header directive.
    if content.contains("reverse_proxy") && !content.contains("X-Content-Type-Options") {
        findings.push(CopilotFinding {
            severity: "warn",
            title: "Missing baseline HTTP security headers".into(),
            detail:
                "Consider adding `X-Content-Type-Options: nosniff` and `Referrer-Policy` headers."
                    .into(),
        });

        let proposed = content.replace(
            "reverse_proxy",
            "header {\n        X-Content-Type-Options nosniff\n        Referrer-Policy strict-origin-when-cross-origin\n    }\n    reverse_proxy",
        );
        if proposed != content {
            proposals.push(CopilotProposal {
                title: "Add baseline security headers to Caddyfile".into(),
                target_path: path.to_string(),
                expected_sha256: sha256.to_string(),
                unified_diff: build_unified_diff(path, content, &proposed),
                proposed_content: proposed,
                requires_mode: "full",
            });
        }
    }
}

/// Produce a clean unified diff comparing original and proposed file contents.
pub fn build_unified_diff(path: &str, before: &str, after: &str) -> String {
    let mut out = format!("--- a/{path}\n+++ b/{path}\n");
    let old_lines: Vec<&str> = before.lines().collect();
    let new_lines: Vec<&str> = after.lines().collect();
    let max_len = old_lines.len().max(new_lines.len());

    out.push_str(&format!(
        "@@ -1,{} +1,{} @@\n",
        old_lines.len(),
        new_lines.len()
    ));

    for i in 0..max_len {
        match (old_lines.get(i), new_lines.get(i)) {
            (Some(a), Some(b)) if a == b => {
                out.push(' ');
                out.push_str(a);
                out.push('\n');
            }
            (Some(a), Some(b)) => {
                out.push('-');
                out.push_str(a);
                out.push('\n');
                out.push('+');
                out.push_str(b);
                out.push('\n');
            }
            (Some(a), None) => {
                out.push('-');
                out.push_str(a);
                out.push('\n');
            }
            (None, Some(b)) => {
                out.push('+');
                out.push_str(b);
                out.push('\n');
            }
            (None, None) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copilot_detects_privileged_compose_and_proposes_diff() {
        let node = Node {
            id: "n1".into(),
            name: "prod-1".into(),
            transport_mode: "agent".into(),
            status: "online".into(),
            capability_mode: "container".into(),
            agent_ed25519_pk: None,
            ssh_host: None,
            ssh_port: None,
            ssh_user: None,
            ssh_host_key_fp: None,
            os_info: None,
            agent_version: None,
            last_seen_at: None,
            created_at: 0,
            updated_at: 0,
            tags: vec![],
        };
        let yaml = "services:\n  app:\n    image: nginx:latest\n    privileged: true\n";
        let resp = run_readonly_diagnosis(
            &node,
            None,
            Some(("/opt/stacks/web/compose.yaml", yaml, "abc123")),
            "audit security",
        );
        assert_eq!(resp.mode, "diagnostic_readonly");
        assert!(resp.findings.iter().any(|f| f.severity == "critical"));
        assert_eq!(resp.proposals.len(), 1);
        assert!(
            resp.proposals[0]
                .unified_diff
                .contains("-    privileged: true")
        );
        assert!(
            resp.proposals[0]
                .unified_diff
                .contains("+    privileged: false")
        );
    }
}
