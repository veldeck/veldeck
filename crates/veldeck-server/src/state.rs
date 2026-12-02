use std::fs;
use std::path::{Path, PathBuf};

use veldeck_core::{CoreError, NodeService};
use veldeck_wire::IdentityKeypair;

#[derive(Clone)]
pub struct AppState {
    pub nodes: NodeService,
    pub server_identity: IdentityKeypair,
    pub public_url: String,
    pub local_bearer_token: Option<String>,
    pub secure_cookie: bool,
    pub backups_dir: PathBuf,
}

impl AppState {
    pub fn server_fingerprint(&self) -> String {
        self.server_identity.public_key().to_hex()
    }

    /// Build the WSS agent connect URL derived from `public_url`.
    pub fn agent_wss_url(&self) -> String {
        let base = self.public_url.trim_end_matches('/');
        let ws_base = if let Some(rest) = base.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = base.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            format!("wss://{base}")
        };
        format!("{ws_base}/agent/v1/connect")
    }
}

pub fn load_or_create_server_identity(path: &Path) -> Result<IdentityKeypair, CoreError> {
    if path.exists() {
        let bytes = fs::read(path)?;
        if bytes.len() != 32 {
            return Err(CoreError::Crypto(format!(
                "server identity file must be 32 bytes, got {}",
                bytes.len()
            )));
        }
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&bytes);
        return Ok(IdentityKeypair::from_secret_bytes(arr));
    }

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let kp = IdentityKeypair::generate();
    write_key_file(path, &kp.to_secret_bytes())?;
    Ok(kp)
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
