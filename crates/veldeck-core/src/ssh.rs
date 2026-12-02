use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use russh::client;
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, decode_secret_key};
use tokio::io::AsyncReadExt;

use crate::crypto::sha256_hex;
use crate::error::CoreError;
use crate::models::{DiskMetricsDto, FileEntryDto, FileReadDto, HostMetricsDto};

const SSH_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

struct VeldeckSshHandler {
    expected_fp: Option<String>,
    observed_fp: Arc<tokio::sync::Mutex<Option<String>>>,
}

impl client::Handler for VeldeckSshHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &russh::keys::PublicKey,
    ) -> Result<bool, Self::Error> {
        let fp = server_public_key.fingerprint(HashAlg::Sha256).to_string();
        *self.observed_fp.lock().await = Some(fp.clone());
        match &self.expected_fp {
            Some(expected) if !expected.is_empty() => Ok(expected == &fp),
            // Trust-On-First-Use (TOFU): caller persists `observed_fp` on first successful connect.
            _ => Ok(true),
        }
    }
}

pub struct SshConnectParams {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth_type: String,
    pub secret: String,
    pub expected_host_key_fp: Option<String>,
}

pub struct SshConnection {
    handle: client::Handle<VeldeckSshHandler>,
    pub observed_host_key_fp: Option<String>,
}

impl SshConnection {
    pub async fn connect(params: &SshConnectParams) -> Result<Self, CoreError> {
        let config = Arc::new(client::Config {
            inactivity_timeout: Some(Duration::from_secs(60)),
            ..Default::default()
        });

        let observed = Arc::new(tokio::sync::Mutex::new(None));
        let handler = VeldeckSshHandler {
            expected_fp: params.expected_host_key_fp.clone(),
            observed_fp: observed.clone(),
        };

        let addr = format!("{}:{}", params.host, params.port);
        let mut handle = tokio::time::timeout(
            SSH_CONNECT_TIMEOUT,
            client::connect(config, addr.as_str(), handler),
        )
        .await
        .map_err(|_| CoreError::Upstream(format!("SSH connect timeout to {addr}")))?
        .map_err(|e| CoreError::Upstream(format!("SSH connect failed: {e}")))?;

        let auth_ok = match params.auth_type.as_str() {
            "password" => handle
                .authenticate_password(&params.user, &params.secret)
                .await
                .map_err(|e| CoreError::Upstream(format!("SSH password auth error: {e}")))?
                .success(),
            "private_key" => {
                let key = decode_secret_key(&params.secret, None)
                    .map_err(|e| CoreError::Validation(format!("invalid SSH private key: {e}")))?;
                let hash_alg = handle
                    .best_supported_rsa_hash()
                    .await
                    .map_err(|e| CoreError::Upstream(format!("SSH hash negotiation failed: {e}")))?
                    .flatten();
                handle
                    .authenticate_publickey(
                        &params.user,
                        PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg),
                    )
                    .await
                    .map_err(|e| CoreError::Upstream(format!("SSH key auth error: {e}")))?
                    .success()
            }
            other => {
                return Err(CoreError::Validation(format!(
                    "unsupported SSH auth_type: {other}"
                )));
            }
        };

        if !auth_ok {
            return Err(CoreError::Unauthorized(
                "SSH authentication rejected".into(),
            ));
        }

        let observed_host_key_fp = observed.lock().await.clone();
        Ok(Self {
            handle,
            observed_host_key_fp,
        })
    }

    pub async fn exec_capture(&self, cmd: &str) -> Result<String, CoreError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH channel open failed: {e}")))?;
        channel
            .exec(true, cmd)
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH exec failed: {e}")))?;

        let mut stream = channel.into_stream();
        let mut buf = Vec::new();
        tokio::time::timeout(Duration::from_secs(15), stream.read_to_end(&mut buf))
            .await
            .map_err(|_| CoreError::Upstream("SSH command timed out".into()))?
            .map_err(|e| CoreError::Upstream(format!("SSH read failed: {e}")))?;

        Ok(String::from_utf8_lossy(&buf).into_owned())
    }

    /// On-demand agentless Linux `/proc` telemetry sampling over SSH exec.
    pub async fn metrics_snapshot(&self) -> Result<HostMetricsDto, CoreError> {
        let probe = "cat /proc/meminfo 2>/dev/null; echo '---LOAD---'; cat /proc/loadavg 2>/dev/null; echo '---UP---'; cat /proc/uptime 2>/dev/null; echo '---DF---'; df -B1 -P 2>/dev/null";
        let out = self.exec_capture(probe).await?;
        Ok(parse_ssh_metrics_output(&out))
    }

    pub async fn list_files(&self, path: &str) -> Result<Vec<FileEntryDto>, CoreError> {
        let escaped = shell_quote(path);
        let cmd =
            format!("LC_ALL=C ls -la --time-style=+%s {escaped} 2>/dev/null || ls -la {escaped}");
        let out = self.exec_capture(&cmd).await?;
        let mut entries = Vec::new();
        for line in out.lines().skip(1) {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 7 {
                continue;
            }
            let perm = parts[0];
            let name = parts[6..].join(" ");
            if name == "." || name == ".." {
                continue;
            }
            entries.push(FileEntryDto {
                name,
                is_dir: perm.starts_with('d'),
                size: parts[4].parse().unwrap_or(0),
                modified_unix_secs: parts[5].parse().unwrap_or(0),
                mode: 0,
            });
        }
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(entries)
    }

    pub async fn read_file(&self, path: &str) -> Result<FileReadDto, CoreError> {
        let escaped = shell_quote(path);
        let cmd = format!("base64 {escaped}");
        let b64 = self.exec_capture(&cmd).await?;
        let compact: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = BASE64
            .decode(compact.as_bytes())
            .map_err(|e| CoreError::Upstream(format!("failed decoding remote file: {e}")))?;
        let sha256 = sha256_hex(&bytes);
        let size = bytes.len() as u64;
        let content = String::from_utf8_lossy(&bytes).into_owned();
        Ok(FileReadDto {
            content,
            sha256,
            size,
        })
    }

    pub async fn write_file_atomic(
        &self,
        path: &str,
        content: &str,
        expected_sha256: &str,
    ) -> Result<String, CoreError> {
        if !expected_sha256.is_empty() {
            let current = self.read_file(path).await?;
            if !current.sha256.eq_ignore_ascii_case(expected_sha256.trim()) {
                return Err(CoreError::Conflict(format!(
                    "file modified externally: expected {}, actual {}",
                    expected_sha256, current.sha256
                )));
            }
        }

        let escaped = shell_quote(path);
        let encoded = BASE64.encode(content.as_bytes());
        let cmd = format!(
            "tmp=$(mktemp \"$(dirname {escaped})/.veldeck.tmp.XXXXXX\") && printf '%s' '{encoded}' | base64 -d > \"$tmp\" && mv -f \"$tmp\" {escaped}"
        );
        let _ = self.exec_capture(&cmd).await?;
        Ok(sha256_hex(content.as_bytes()))
    }

    pub async fn open_pty_channel(
        &self,
        cols: u32,
        rows: u32,
    ) -> Result<russh::Channel<client::Msg>, CoreError> {
        let channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH PTY channel open failed: {e}")))?;
        channel
            .request_pty(false, "xterm-256color", cols, rows, 0, 0, &[])
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH request_pty failed: {e}")))?;
        channel
            .request_shell(false)
            .await
            .map_err(|e| CoreError::Upstream(format!("SSH request_shell failed: {e}")))?;
        Ok(channel)
    }
}

fn shell_quote(input: &str) -> String {
    format!("'{}'", input.replace('\'', "'\\''"))
}

fn parse_ssh_metrics_output(out: &str) -> HostMetricsDto {
    let timestamp_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    let mut mem_total = 0u64;
    let mut mem_avail = 0u64;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;
    let mut load = (0.0, 0.0, 0.0);
    let mut uptime_secs = 0u64;
    let mut disks = Vec::new();

    let mut section = "MEM";
    for line in out.lines() {
        match line.trim() {
            "---LOAD---" => {
                section = "LOAD";
                continue;
            }
            "---UP---" => {
                section = "UP";
                continue;
            }
            "---DF---" => {
                section = "DF";
                continue;
            }
            _ => {}
        }

        match section {
            "MEM" => {
                let mut parts = line.split_whitespace();
                let (Some(k), Some(v)) = (parts.next(), parts.next()) else {
                    continue;
                };
                let bytes = v.parse::<u64>().unwrap_or(0).saturating_mul(1024);
                match k {
                    "MemTotal:" => mem_total = bytes,
                    "MemAvailable:" => mem_avail = bytes,
                    "SwapTotal:" => swap_total = bytes,
                    "SwapFree:" => swap_free = bytes,
                    _ => {}
                }
            }
            "LOAD" => {
                let mut p = line.split_whitespace();
                load.0 = p.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                load.1 = p.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                load.2 = p.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
            }
            "UP" => {
                if let Some(secs) = line
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                {
                    uptime_secs = secs.max(0.0) as u64;
                }
            }
            "DF" => {
                let p: Vec<&str> = line.split_whitespace().collect();
                if p.len() >= 6 && p[0].starts_with("/dev/") {
                    let total_bytes = p[1].parse::<u64>().unwrap_or(0);
                    let used_bytes = p[2].parse::<u64>().unwrap_or(0);
                    if total_bytes > 0 {
                        disks.push(DiskMetricsDto {
                            mount_point: p[5].to_string(),
                            used_bytes,
                            total_bytes,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    HostMetricsDto {
        timestamp_unix_ms,
        cpu_usage_percent: 0.0,
        memory_used_bytes: mem_total.saturating_sub(mem_avail),
        memory_total_bytes: mem_total,
        swap_used_bytes: swap_total.saturating_sub(swap_free),
        swap_total_bytes: swap_total,
        load_avg_1m: load.0,
        load_avg_5m: load.1,
        load_avg_15m: load.2,
        uptime_secs,
        net_rx_bytes: 0,
        net_tx_bytes: 0,
        disks,
    }
}
