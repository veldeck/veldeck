use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use rand::RngCore;
use tokio::process::Command;
use veldeck_proto::v1::{
    ApplyConfigResponse, CapabilityMode, CommandOutputResponse, ComposeActionRequest,
    ComposeApplyRequest, ComposeListProjectsResponse, ComposeProjectInfo, ComposeRequest,
    ComposeResponse, ErrorResponse, GitCommitInfo, GitHistoryRequest, GitHistoryResponse,
    GitRollbackRequest, compose_request, compose_response,
};
use veldeck_wire::MuxStream;
use veldeck_wire::codec::{read_proto_frame, write_proto_frame};

use crate::files::sha256_hex;

/// Sensitive host paths blocked from bind mounts under `container` mode.
const SENSITIVE_HOST_MOUNTS: &[&str] = &[
    "/var/run/docker.sock",
    "/run/docker.sock",
    "/etc",
    "/root",
    "/proc",
    "/sys",
    "/dev",
    "/boot",
    "/var/lib/veldeck",
];

pub async fn handle_compose_stream(
    mut stream: MuxStream,
    local_mode: CapabilityMode,
    allowed_roots: &[PathBuf],
) {
    let req: ComposeRequest = match read_proto_frame(&mut stream).await {
        Ok(r) => r,
        Err(_) => return,
    };

    let response = match req.op {
        Some(compose_request::Op::ListProjects(_)) => handle_list_projects(allowed_roots),
        Some(compose_request::Op::Action(r)) => handle_action(r, local_mode, allowed_roots).await,
        Some(compose_request::Op::Apply(r)) => handle_apply(r, local_mode, allowed_roots).await,
        Some(compose_request::Op::GitHistory(r)) => {
            handle_git_history(r, local_mode, allowed_roots).await
        }
        Some(compose_request::Op::GitRollback(r)) => {
            handle_git_rollback(r, local_mode, allowed_roots).await
        }
        None => err_resp("INVALID_REQUEST", "missing compose operation"),
    };

    let _ = write_proto_frame(&mut stream, &response).await;
}

/// Static policy scan enforced in `container` mode to prevent root-equivalent
/// container escalations (`privileged: true`, host namespaces, or sensitive host mounts).
pub fn validate_compose_policy(yaml: &str, mode: CapabilityMode) -> Result<(), String> {
    if mode == CapabilityMode::Full {
        return Ok(());
    }

    for (idx, raw_line) in yaml.lines().enumerate() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();

        if lower == "privileged: true" || lower.starts_with("privileged: true ") {
            return Err(format!(
                "policy violation at line {}: 'privileged: true' is forbidden in container mode",
                idx + 1
            ));
        }
        if lower == "pid: host" || lower == "pid: \"host\"" || lower == "pid: 'host'" {
            return Err(format!(
                "policy violation at line {}: 'pid: host' is forbidden in container mode",
                idx + 1
            ));
        }
        if lower == "network_mode: host"
            || lower == "network_mode: \"host\""
            || lower == "network_mode: 'host'"
        {
            return Err(format!(
                "policy violation at line {}: 'network_mode: host' is forbidden in container mode",
                idx + 1
            ));
        }

        // Check volume bind-mount sources (`- /host:/container` or `source: /host`).
        if let Some(host_src) = extract_bind_mount_source(line) {
            let norm = host_src.trim_end_matches('/');
            if norm.is_empty() && host_src.starts_with('/') {
                return Err(format!(
                    "policy violation at line {}: mounting host root '/' is forbidden in container mode",
                    idx + 1
                ));
            }
            for blocked in SENSITIVE_HOST_MOUNTS {
                if norm == *blocked || norm.starts_with(&format!("{blocked}/")) {
                    return Err(format!(
                        "policy violation at line {}: mounting sensitive host path '{host_src}' is forbidden in container mode",
                        idx + 1
                    ));
                }
            }
        }
    }

    Ok(())
}

fn extract_bind_mount_source(line: &str) -> Option<&str> {
    if let Some(rest) = line.strip_prefix("- ") {
        let item = rest.trim().trim_matches('"').trim_matches('\'');
        if item.starts_with('/')
            && let Some((src, _)) = item.split_once(':')
        {
            return Some(src.trim());
        }
    }
    if let Some(rest) = line.strip_prefix("source:") {
        let val = rest.trim().trim_matches('"').trim_matches('\'');
        if val.starts_with('/') {
            return Some(val);
        }
    }
    None
}

fn verify_project_dir(
    project_dir: &str,
    mode: CapabilityMode,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf, ComposeResponse> {
    let canonical = fs::canonicalize(project_dir).map_err(|e| {
        err_resp(
            "FS_ERROR",
            format!("cannot resolve project_dir '{project_dir}': {e}"),
        )
    })?;
    if !canonical.is_dir() {
        return Err(err_resp(
            "VALIDATION_ERROR",
            "project_dir must be a directory",
        ));
    }

    if mode != CapabilityMode::Full {
        if allowed_roots.is_empty() {
            return Err(err_resp(
                "CAPABILITY_DENIED",
                "container mode requires --allowed-compose-root configured locally",
            ));
        }
        let mut allowed = false;
        for root in allowed_roots {
            if let Ok(canon_root) = fs::canonicalize(root)
                && canonical.starts_with(&canon_root)
            {
                allowed = true;
                break;
            }
        }
        if !allowed {
            return Err(err_resp(
                "CAPABILITY_DENIED",
                format!(
                    "project directory '{}' is outside locally allowlisted compose roots",
                    canonical.display()
                ),
            ));
        }
    }

    Ok(canonical)
}

fn find_compose_file(dir: &Path) -> Option<PathBuf> {
    for candidate in [
        "compose.yaml",
        "compose.yml",
        "docker-compose.yml",
        "docker-compose.yaml",
    ] {
        let p = dir.join(candidate);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn handle_list_projects(allowed_roots: &[PathBuf]) -> ComposeResponse {
    let mut projects = Vec::new();
    for root in allowed_roots {
        let Ok(canon_root) = fs::canonicalize(root) else {
            continue;
        };
        if let Some(cf) = find_compose_file(&canon_root) {
            projects.push(make_project_info(&canon_root, &cf));
        }
        if let Ok(entries) = fs::read_dir(&canon_root) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir()
                    && let Some(cf) = find_compose_file(&p)
                {
                    projects.push(make_project_info(&p, &cf));
                }
            }
        }
    }
    projects.sort_by(|a, b| a.project_dir.cmp(&b.project_dir));
    ComposeResponse {
        result: Some(compose_response::Result::ListProjects(
            ComposeListProjectsResponse { projects },
        )),
    }
}

fn make_project_info(dir: &Path, compose_file: &Path) -> ComposeProjectInfo {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "root".into());
    ComposeProjectInfo {
        name,
        project_dir: dir.display().to_string(),
        compose_file: compose_file.display().to_string(),
        has_git: dir.join(".git").exists(),
    }
}

async fn handle_action(
    req: ComposeActionRequest,
    mode: CapabilityMode,
    allowed_roots: &[PathBuf],
) -> ComposeResponse {
    let dir = match verify_project_dir(&req.project_dir, mode, allowed_roots) {
        Ok(d) => d,
        Err(resp) => return resp,
    };

    if let Some(cf) = find_compose_file(&dir)
        && let Ok(content) = fs::read_to_string(&cf)
        && let Err(violation) = validate_compose_policy(&content, mode)
    {
        return err_resp("POLICY_DENIED", violation);
    }

    let args: Vec<String> = match req.action.as_str() {
        "ps" => vec!["compose".into(), "ps".into()],
        "config" => vec!["compose".into(), "config".into(), "-q".into()],
        "pull" => vec!["compose".into(), "pull".into()],
        "up" => vec!["compose".into(), "up".into(), "-d".into()],
        "down" => vec!["compose".into(), "down".into()],
        "restart" => vec!["compose".into(), "restart".into()],
        "logs" => {
            let tail = req.tail_lines.clamp(10, 500);
            vec![
                "compose".into(),
                "logs".into(),
                "--tail".into(),
                tail.to_string(),
            ]
        }
        other => {
            return err_resp(
                "VALIDATION_ERROR",
                format!("compose action '{other}' is not allowlisted"),
            );
        }
    };

    run_compose_cmd(&dir, &args).await
}

async fn handle_apply(
    req: ComposeApplyRequest,
    mode: CapabilityMode,
    allowed_roots: &[PathBuf],
) -> ComposeResponse {
    let dir = match verify_project_dir(&req.project_dir, mode, allowed_roots) {
        Ok(d) => d,
        Err(resp) => return resp,
    };

    // 1. Static policy filter (blocks root-equivalent container escapes in container mode).
    if let Err(violation) = validate_compose_policy(&req.content, mode) {
        return err_resp("POLICY_DENIED", violation);
    }

    let target = find_compose_file(&dir).unwrap_or_else(|| dir.join("compose.yaml"));

    // 2. Optimistic lock check before writing.
    if !req.expected_sha256.is_empty() {
        match fs::read(&target) {
            Ok(existing) => {
                let actual = sha256_hex(&existing);
                if !actual.eq_ignore_ascii_case(req.expected_sha256.trim()) {
                    return err_resp(
                        "FILE_CONFLICT",
                        format!(
                            "compose file changed externally: expected {}, actual {}",
                            req.expected_sha256, actual
                        ),
                    );
                }
            }
            Err(e) => {
                return err_resp(
                    "FILE_CONFLICT",
                    format!("cannot verify expected_sha256: {e}"),
                );
            }
        }
    }

    // 3. Stage temp sibling file and validate with docker/podman compose if installed.
    let mut suffix = [0u8; 6];
    rand::rngs::OsRng.fill_bytes(&mut suffix);
    let tmp_path = dir.join(format!(".veldeck.compose.{:02x?}.yaml", suffix[0]));
    if let Err(e) = write_temp_file(&tmp_path, req.content.as_bytes()) {
        return err_resp("FS_ERROR", format!("failed staging temp compose file: {e}"));
    }

    let (validated, mut validation_out) = match validate_compose_file(&dir, &tmp_path).await {
        Ok(out) => (true, out),
        Err(err_msg) => {
            let _ = fs::remove_file(&tmp_path);
            return err_resp("VALIDATION_ERROR", err_msg);
        }
    };

    if req.dry_run_only {
        let _ = fs::remove_file(&tmp_path);
        return ComposeResponse {
            result: Some(compose_response::Result::Apply(ApplyConfigResponse {
                validated,
                applied: false,
                new_sha256: sha256_hex(req.content.as_bytes()),
                git_commit: String::new(),
                output: validation_out,
            })),
        };
    }

    // 4. Atomic rename into place.
    if let Err(e) = fs::rename(&tmp_path, &target) {
        let _ = fs::remove_file(&tmp_path);
        return err_resp("FS_ERROR", format!("atomic rename failed: {e}"));
    }
    let new_sha256 = sha256_hex(req.content.as_bytes());

    // 5. Local Git snapshot commit (Files are the source of truth).
    let commit_msg = if req.commit_message.trim().is_empty() {
        "veldeck: update compose configuration".to_string()
    } else {
        req.commit_message.clone()
    };
    let git_commit = git_commit_file(&dir, &target, &commit_msg).await;

    // 6. Optionally run `compose up -d`.
    if req.run_up {
        let up_res = run_compose_cmd(&dir, &["compose".into(), "up".into(), "-d".into()]).await;
        if let Some(compose_response::Result::CommandOutput(cmd)) = up_res.result {
            if !cmd.stdout.is_empty() {
                validation_out.push('\n');
                validation_out.push_str(&cmd.stdout);
            }
            if !cmd.stderr.is_empty() {
                validation_out.push('\n');
                validation_out.push_str(&cmd.stderr);
            }
        }
    }

    ComposeResponse {
        result: Some(compose_response::Result::Apply(ApplyConfigResponse {
            validated,
            applied: true,
            new_sha256,
            git_commit,
            output: validation_out,
        })),
    }
}

async fn handle_git_history(
    req: GitHistoryRequest,
    mode: CapabilityMode,
    allowed_roots: &[PathBuf],
) -> ComposeResponse {
    let target = Path::new(&req.target_path);
    let dir_path = if target.is_dir() {
        target
    } else {
        target.parent().unwrap_or(Path::new("."))
    };
    let dir = match verify_project_dir(&dir_path.display().to_string(), mode, allowed_roots) {
        Ok(d) => d,
        Err(resp) => return resp,
    };

    let limit = req.limit.clamp(1, 50);
    let out = Command::new("git")
        .current_dir(&dir)
        .args([
            "log",
            &format!("-n{limit}"),
            "--format=%H%x1f%an%x1f%at%x1f%s",
        ])
        .output()
        .await;

    let Ok(output) = out else {
        return ComposeResponse {
            result: Some(compose_response::Result::GitHistory(GitHistoryResponse {
                commits: Vec::new(),
            })),
        };
    };

    let mut commits = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let parts: Vec<&str> = line.split('\x1f').collect();
        if parts.len() == 4 {
            commits.push(GitCommitInfo {
                hash: parts[0].to_string(),
                author: parts[1].to_string(),
                timestamp_unix_secs: parts[2].parse().unwrap_or(0),
                message: parts[3].to_string(),
            });
        }
    }

    ComposeResponse {
        result: Some(compose_response::Result::GitHistory(GitHistoryResponse {
            commits,
        })),
    }
}

async fn handle_git_rollback(
    req: GitRollbackRequest,
    mode: CapabilityMode,
    allowed_roots: &[PathBuf],
) -> ComposeResponse {
    if req.commit_hash.len() < 7
        || req.commit_hash.len() > 64
        || !req.commit_hash.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return err_resp("VALIDATION_ERROR", "invalid git commit hash");
    }

    let target = Path::new(&req.target_path);
    let dir_path = if target.is_dir() {
        target
    } else {
        target.parent().unwrap_or(Path::new("."))
    };
    let dir = match verify_project_dir(&dir_path.display().to_string(), mode, allowed_roots) {
        Ok(d) => d,
        Err(resp) => return resp,
    };

    let compose_file = find_compose_file(&dir).unwrap_or_else(|| dir.join("compose.yaml"));
    let rel_name = compose_file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "compose.yaml".into());

    let checkout = Command::new("git")
        .current_dir(&dir)
        .args(["checkout", &req.commit_hash, "--", &rel_name])
        .output()
        .await;

    match checkout {
        Ok(o) if o.status.success() => {
            let new_bytes = fs::read(&compose_file).unwrap_or_default();
            let new_sha256 = sha256_hex(&new_bytes);
            let commit_msg = format!(
                "veldeck: rollback {} to {}",
                rel_name,
                &req.commit_hash[..7]
            );
            let git_commit = git_commit_file(&dir, &compose_file, &commit_msg).await;

            let mut output = format!("Rolled back {rel_name} to {}", req.commit_hash);
            if req.reload_after {
                let up_res =
                    run_compose_cmd(&dir, &["compose".into(), "up".into(), "-d".into()]).await;
                if let Some(compose_response::Result::CommandOutput(cmd)) = up_res.result {
                    output.push('\n');
                    output.push_str(&cmd.stdout);
                    output.push_str(&cmd.stderr);
                }
            }

            ComposeResponse {
                result: Some(compose_response::Result::Apply(ApplyConfigResponse {
                    validated: true,
                    applied: true,
                    new_sha256,
                    git_commit,
                    output,
                })),
            }
        }
        Ok(o) => err_resp("GIT_ERROR", String::from_utf8_lossy(&o.stderr).into_owned()),
        Err(e) => err_resp("GIT_ERROR", format!("failed running git checkout: {e}")),
    }
}

async fn detect_container_cli() -> Option<&'static str> {
    for bin in ["docker", "podman"] {
        if let Ok(st) = Command::new(bin).arg("--version").output().await
            && st.status.success()
        {
            return Some(bin);
        }
    }
    None
}

async fn validate_compose_file(dir: &Path, tmp_file: &Path) -> Result<String, String> {
    let Some(cli) = detect_container_cli().await else {
        // Fallback when container engine is not installed in test/minimal environments:
        // static policy check already passed; ensure non-empty valid YAML-like text.
        let text = fs::read_to_string(tmp_file).map_err(|e| e.to_string())?;
        if !text.contains("services:") {
            return Err("compose validation failed: missing top-level 'services:' key".into());
        }
        return Ok("static compose check passed (docker/podman CLI not present on host)".into());
    };

    let out = Command::new(cli)
        .current_dir(dir)
        .args([
            "compose",
            "-f",
            &tmp_file.display().to_string(),
            "config",
            "-q",
        ])
        .output()
        .await
        .map_err(|e| format!("failed executing {cli} compose config: {e}"))?;

    if !out.status.success() {
        return Err(format!(
            "{cli} compose config failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(format!("{cli} compose config validation succeeded"))
}

async fn run_compose_cmd(dir: &Path, args: &[String]) -> ComposeResponse {
    let Some(cli) = detect_container_cli().await else {
        return err_resp(
            "RUNTIME_MISSING",
            "neither docker nor podman is installed on host",
        );
    };

    match Command::new(cli).current_dir(dir).args(args).output().await {
        Ok(out) => ComposeResponse {
            result: Some(compose_response::Result::CommandOutput(
                CommandOutputResponse {
                    exit_code: out.status.code().unwrap_or(-1),
                    stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                },
            )),
        },
        Err(e) => err_resp("EXEC_ERROR", format!("failed running {cli}: {e}")),
    }
}

pub async fn git_commit_file(dir: &Path, file: &Path, message: &str) -> String {
    if !dir.join(".git").exists() {
        let _ = Command::new("git")
            .current_dir(dir)
            .arg("init")
            .output()
            .await;
    }
    let rel = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".".into());

    let _ = Command::new("git")
        .current_dir(dir)
        .args(["add", &rel])
        .output()
        .await;

    let _ = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Veldeck",
            "-c",
            "user.email=veldeck@localhost",
            "commit",
            "-m",
            message,
        ])
        .output()
        .await;

    Command::new("git")
        .current_dir(dir)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .await
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn write_temp_file(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    f.write_all(content)?;
    f.sync_all()?;
    Ok(())
}

fn err_resp(code: &str, message: impl Into<String>) -> ComposeResponse {
    ComposeResponse {
        result: Some(compose_response::Result::Error(ErrorResponse {
            code: code.into(),
            message: message.into(),
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_mode_blocks_privileged_and_docker_sock_mounts() {
        let bad_priv = "services:\n  app:\n    image: alpine\n    privileged: true\n";
        assert!(validate_compose_policy(bad_priv, CapabilityMode::Container).is_err());
        assert!(validate_compose_policy(bad_priv, CapabilityMode::Full).is_ok());

        let bad_sock =
            "services:\n  app:\n    volumes:\n      - /var/run/docker.sock:/var/run/docker.sock\n";
        assert!(validate_compose_policy(bad_sock, CapabilityMode::Container).is_err());

        let bad_root = "services:\n  app:\n    volumes:\n      - /:/host\n";
        assert!(validate_compose_policy(bad_root, CapabilityMode::Container).is_err());

        let safe = "services:\n  web:\n    image: caddy:2\n    volumes:\n      - ./Caddyfile:/etc/caddy/Caddyfile:ro\n";
        assert!(validate_compose_policy(safe, CapabilityMode::Container).is_ok());
    }
}
