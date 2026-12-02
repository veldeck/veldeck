use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use rand::RngCore;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Command;
use veldeck_proto::v1::{
    ApplyConfigResponse, CaddyApplyRequest, CaddyRequest, CaddyResponse, CaddyStatusRequest,
    CaddyStatusResponse, CapabilityMode, ErrorResponse, caddy_request, caddy_response,
};
use veldeck_wire::MuxStream;
use veldeck_wire::codec::{read_proto_frame, write_proto_frame};

use crate::compose::git_commit_file;
use crate::files::sha256_hex;

/// Handle Caddy operations with strict write/read separation:
/// - `Status` is strictly read-only GET against local Caddy Admin API (allowed in all modes).
/// - `Apply` writes native `Caddyfile` (sole write source of truth), validates, commits, and reloads (`full` mode only).
pub async fn handle_caddy_stream(mut stream: MuxStream, local_mode: CapabilityMode) {
    let req: CaddyRequest = match read_proto_frame(&mut stream).await {
        Ok(r) => r,
        Err(_) => return,
    };

    let response = match req.op {
        Some(caddy_request::Op::Status(r)) => handle_read_only_status(r).await,
        Some(caddy_request::Op::Apply(r)) => {
            if local_mode != CapabilityMode::Full {
                err_resp(
                    "CAPABILITY_DENIED",
                    "editing Caddyfile requires local full capability mode",
                )
            } else {
                handle_apply_caddyfile(r).await
            }
        }
        None => err_resp("INVALID_REQUEST", "missing caddy operation"),
    };

    let _ = write_proto_frame(&mut stream, &response).await;
}

/// Minimal zero-dependency HTTP/1.1 GET probe against local Caddy Admin API.
/// Only allows loopback addresses and only issues GET requests (read-only).
async fn handle_read_only_status(req: CaddyStatusRequest) -> CaddyResponse {
    let addr = if req.admin_addr.trim().is_empty() {
        "127.0.0.1:2019".to_string()
    } else {
        req.admin_addr.trim().to_string()
    };

    // Enforce loopback-only target so this stream cannot be abused as an SSRF proxy.
    if !(addr.starts_with("127.0.0.1:")
        || addr.starts_with("[::1]:")
        || addr.starts_with("localhost:"))
    {
        return err_resp(
            "VALIDATION_ERROR",
            "Caddy Admin API inspection is restricted to loopback addresses",
        );
    }

    let upstreams = local_http_get(&addr, "/reverse_proxy/upstreams").await;
    let config = local_http_get(&addr, "/config/").await;

    match (upstreams, config) {
        (Ok(up_body), Ok(cfg_body)) => {
            let summary = format!("{} bytes active runtime JSON", cfg_body.len());
            CaddyResponse {
                result: Some(caddy_response::Result::Status(CaddyStatusResponse {
                    reachable: true,
                    admin_addr: addr,
                    upstreams_json: up_body,
                    config_summary: summary,
                })),
            }
        }
        (Ok(up_body), Err(_)) => CaddyResponse {
            result: Some(caddy_response::Result::Status(CaddyStatusResponse {
                reachable: true,
                admin_addr: addr,
                upstreams_json: up_body,
                config_summary: "reachable".into(),
            })),
        },
        (Err(_), Ok(cfg_body)) => CaddyResponse {
            result: Some(caddy_response::Result::Status(CaddyStatusResponse {
                reachable: true,
                admin_addr: addr,
                upstreams_json: "[]".into(),
                config_summary: format!("{} bytes active runtime JSON", cfg_body.len()),
            })),
        },
        (Err(e), Err(_)) => CaddyResponse {
            result: Some(caddy_response::Result::Status(CaddyStatusResponse {
                reachable: false,
                admin_addr: addr,
                upstreams_json: "[]".into(),
                config_summary: format!("unreachable: {e}"),
            })),
        },
    }
}

async fn local_http_get(addr: &str, path: &str) -> Result<String, std::io::Error> {
    let mut tcp = tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(addr))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "connect timeout"))??;

    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAccept: application/json\r\n\r\n"
    );
    tcp.write_all(req.as_bytes()).await?;
    let mut raw = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(2), tcp.read_to_end(&mut raw)).await;
    let text = String::from_utf8_lossy(&raw);
    if let Some((_, body)) = text.split_once("\r\n\r\n") {
        Ok(body.trim().to_string())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "malformed HTTP response",
        ))
    }
}

async fn handle_apply_caddyfile(req: CaddyApplyRequest) -> CaddyResponse {
    if req.caddyfile_path.trim().is_empty() {
        return err_resp("VALIDATION_ERROR", "caddyfile_path is required");
    }

    let target = Path::new(&req.caddyfile_path);

    if !req.expected_sha256.is_empty() {
        match fs::read(target) {
            Ok(existing) => {
                let actual = sha256_hex(&existing);
                if !actual.eq_ignore_ascii_case(req.expected_sha256.trim()) {
                    return err_resp(
                        "FILE_CONFLICT",
                        format!(
                            "Caddyfile changed externally: expected {}, actual {}",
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

    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut suffix = [0u8; 4];
    rand::rngs::OsRng.fill_bytes(&mut suffix);
    let tmp_path = parent.join(format!(".veldeck.Caddyfile.{:02x}", suffix[0]));

    let stage_res = (|| -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)?;
        f.write_all(req.content.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = stage_res {
        return err_resp("FS_ERROR", format!("failed staging temp Caddyfile: {e}"));
    }

    let mut output = match validate_caddyfile(&tmp_path).await {
        Ok(msg) => msg,
        Err(err_msg) => {
            let _ = fs::remove_file(&tmp_path);
            return err_resp("VALIDATION_ERROR", err_msg);
        }
    };

    if req.dry_run_only {
        let _ = fs::remove_file(&tmp_path);
        return CaddyResponse {
            result: Some(caddy_response::Result::Apply(ApplyConfigResponse {
                validated: true,
                applied: false,
                new_sha256: sha256_hex(req.content.as_bytes()),
                git_commit: String::new(),
                output,
            })),
        };
    }

    if let Err(e) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return err_resp("FS_ERROR", format!("atomic rename failed: {e}"));
    }
    let new_sha256 = sha256_hex(req.content.as_bytes());

    let commit_msg = if req.commit_message.trim().is_empty() {
        "veldeck: update Caddyfile".to_string()
    } else {
        req.commit_message
    };
    let git_commit = git_commit_file(parent, target, &commit_msg).await;

    if req.reload
        && let Ok(out) = Command::new("caddy")
            .args([
                "reload",
                "--config",
                &target.display().to_string(),
                "--adapter",
                "caddyfile",
            ])
            .output()
            .await
    {
        output.push('\n');
        if out.status.success() {
            output.push_str("caddy reload succeeded");
        } else {
            output.push_str(&format!(
                "caddy reload failed: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }

    CaddyResponse {
        result: Some(caddy_response::Result::Apply(ApplyConfigResponse {
            validated: true,
            applied: true,
            new_sha256,
            git_commit,
            output,
        })),
    }
}

async fn validate_caddyfile(path: &Path) -> Result<String, String> {
    match Command::new("caddy")
        .args([
            "validate",
            "--config",
            &path.display().to_string(),
            "--adapter",
            "caddyfile",
        ])
        .output()
        .await
    {
        Ok(out) if out.status.success() => Ok("caddy validate succeeded".into()),
        Ok(out) => Err(format!(
            "caddy validate failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )),
        Err(_) => {
            // Basic brace-balance sanity check when `caddy` CLI isn't installed on host.
            let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
            let mut depth = 0i32;
            for ch in text.chars() {
                if ch == '{' {
                    depth += 1;
                } else if ch == '}' {
                    depth -= 1;
                    if depth < 0 {
                        return Err("Caddyfile syntax error: unmatched '}'".into());
                    }
                }
            }
            if depth != 0 {
                return Err("Caddyfile syntax error: unclosed '{'".into());
            }
            Ok("static Caddyfile check passed (caddy CLI not present on host)".into())
        }
    }
}

fn err_resp(code: &str, message: impl Into<String>) -> CaddyResponse {
    CaddyResponse {
        result: Some(caddy_response::Result::Error(ErrorResponse {
            code: code.into(),
            message: message.into(),
        })),
    }
}
