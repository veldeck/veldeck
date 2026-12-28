use std::fs;
use std::net::{IpAddr, UdpSocket};
use std::path::{Path, PathBuf};

use veldeck_core::crypto::{load_or_create_protected_key_32, random_token_hex};
use veldeck_core::{CoreError, NodeService};
use veldeck_wire::IdentityKeypair;

#[derive(Clone)]
pub struct AppState {
    pub nodes: NodeService,
    pub server_identity: IdentityKeypair,
    pub public_url: String,
    pub local_bearer_token: Option<String>,
    pub desktop_local_mode: bool,
    pub secure_cookie: bool,
    pub backups_dir: PathBuf,
    pub setup_key_path: PathBuf,
}

impl AppState {
    pub fn server_fingerprint(&self) -> String {
        self.server_identity.public_key().to_hex()
    }

    pub fn derive_ws_url(http_base: &str) -> String {
        let base = http_base.trim().trim_end_matches('/');
        let ws_base = if let Some(rest) = base.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = base.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            format!("wss://{base}")
        };
        format!("{ws_base}/agent/v1/connect")
    }

    pub fn is_loopback_or_wildcard_url(raw_url: &str) -> bool {
        let no_scheme = raw_url
            .trim()
            .strip_prefix("https://")
            .or_else(|| raw_url.trim().strip_prefix("http://"))
            .or_else(|| raw_url.trim().strip_prefix("wss://"))
            .or_else(|| raw_url.trim().strip_prefix("ws://"))
            .unwrap_or(raw_url.trim());
        let host_port = no_scheme.split('/').next().unwrap_or("");
        let host = if let Some(rest) = host_port.strip_prefix('[') {
            rest.split(']').next().unwrap_or("")
        } else {
            host_port.split(':').next().unwrap_or("")
        };
        let lower = host.to_ascii_lowercase();
        lower == "127.0.0.1"
            || lower == "localhost"
            || lower == "0.0.0.0"
            || lower == "::1"
            || lower == "::"
            || lower.starts_with("127.")
    }

    /// Locate a pre-built Linux agent binary for same-origin one-click installation.
    pub fn resolve_agent_binary(&self, arch: &str) -> Option<PathBuf> {
        if !matches!(arch, "amd64" | "arm64") {
            return None;
        }
        let filename = format!("veldeck-agent-linux-{arch}");
        let mut dirs = Vec::<PathBuf>::new();
        if let Ok(env_dir) = std::env::var("VELDECK_AGENT_BIN_DIR")
            && !env_dir.trim().is_empty()
        {
            dirs.push(PathBuf::from(env_dir.trim()));
        }
        if let Some(data_dir) = self.backups_dir.parent() {
            dirs.push(data_dir.join("agents"));
        }
        dirs.push(PathBuf::from("/usr/local/share/veldeck/agents"));
        if let Ok(exe) = std::env::current_exe()
            && let Some(exe_dir) = exe.parent()
        {
            dirs.push(exe_dir.join("agents"));
        }

        dirs.into_iter()
            .map(|dir| dir.join(&filename))
            .find(|candidate| candidate.is_file())
    }

    pub fn bundled_agent_arches(&self) -> Vec<String> {
        ["amd64", "arm64"]
            .into_iter()
            .filter(|arch| self.resolve_agent_binary(arch).is_some())
            .map(ToString::to_string)
            .collect()
    }

    /// Build the WSS agent connect URL derived from `public_url`.
    pub fn agent_wss_url(&self) -> String {
        Self::derive_ws_url(&self.public_url)
    }
}

/// Inspect the OS routing table via a connectionless UDP connect to find the primary LAN IPv4 address.
pub fn detect_lan_ipv4() -> Option<String> {
    for probe_target in ["8.8.8.8:80", "1.1.1.1:80", "192.168.0.1:80", "10.0.0.1:80"] {
        let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
            continue;
        };
        if sock.connect(probe_target).is_err() {
            continue;
        }
        if let Ok(addr) = sock.local_addr()
            && let IpAddr::V4(v4) = addr.ip()
            && !v4.is_loopback()
            && !v4.is_unspecified()
            && !v4.is_link_local()
        {
            return Some(v4.to_string());
        }
    }
    None
}

pub fn default_lan_http_url(port: u16, fallback: &str) -> String {
    if let Some(ip) = detect_lan_ipv4() {
        format!("http://{ip}:{port}")
    } else {
        fallback.trim().trim_end_matches('/').to_string()
    }
}

pub fn load_or_create_server_identity(path: &Path) -> Result<IdentityKeypair, CoreError> {
    let arr = load_or_create_protected_key_32(path)?;
    Ok(IdentityKeypair::from_secret_bytes(arr))
}

#[cfg(unix)]
fn write_key_file(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

#[cfg(not(unix))]
fn write_key_file(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    fs::write(path, bytes)
}

/// Ensure a persisted one-time initialization key exists on disk until setup completes.
pub fn ensure_initial_setup_key(path: &Path) -> Result<String, CoreError> {
    if path.exists() {
        let existing = fs::read_to_string(path)?;
        let trimmed = existing.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
        let _ = fs::remove_file(path);
    }

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let key = format!("vdk-init-{}", random_token_hex(16));
    write_key_file(path, format!("{key}\n").as_bytes())?;
    Ok(key)
}

pub fn read_initial_setup_key(path: &Path) -> Result<Option<String>, CoreError> {
    if !path.exists() {
        return Ok(None);
    }
    let content = fs::read_to_string(path)?;
    let trimmed = content.trim();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed.to_string()))
    }
}

pub fn remove_initial_setup_key(path: &Path) {
    let _ = fs::remove_file(path);
}
