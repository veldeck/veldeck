use std::fs;
use std::path::{Path, PathBuf};

use veldeck_proto::v1::CapabilityMode;
use veldeck_wire::IdentityKeypair;

pub const DEFAULT_KEY_FILE: &str = "/var/lib/veldeck-agent/identity.key";

#[derive(Debug, Clone)]
pub struct AgentConfig {
    pub server_url: String,
    pub server_fingerprint: Option<String>,
    pub enroll_token: Option<String>,
    pub capability_mode: CapabilityMode,
    pub key_file: PathBuf,
    pub allowed_compose_roots: Vec<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("missing required argument or env: {0}")]
    MissingRequired(&'static str),

    #[error("invalid value for {flag}: {value}")]
    InvalidValue { flag: &'static str, value: String },

    #[error("unknown CLI argument: {0}")]
    UnknownArg(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("help requested")]
    HelpRequested,

    #[error("version requested")]
    VersionRequested,
}

impl AgentConfig {
    /// Parse CLI flags with environment variable fallbacks (zero external CLI crate).
    pub fn from_args_and_env() -> Result<Self, ConfigError> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        Self::parse_from(&args)
    }

    pub fn parse_from(args: &[String]) -> Result<Self, ConfigError> {
        let mut server_url = std::env::var("VELDECK_SERVER").ok();
        let mut server_fingerprint = std::env::var("VELDECK_SERVER_FINGERPRINT").ok();
        let mut enroll_token = std::env::var("VELDECK_ENROLL_TOKEN").ok();
        let mut mode_str = std::env::var("VELDECK_MODE").ok();
        let mut key_file = std::env::var("VELDECK_KEY_FILE")
            .ok()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_KEY_FILE));
        let mut allowed_compose_roots: Vec<PathBuf> =
            std::env::var("VELDECK_ALLOWED_COMPOSE_ROOTS")
                .ok()
                .map(|v| {
                    v.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(PathBuf::from)
                        .collect()
                })
                .unwrap_or_default();

        let mut i = 0;
        while i < args.len() {
            let arg = args[i].as_str();
            match arg {
                "-h" | "--help" => return Err(ConfigError::HelpRequested),
                "-V" | "--version" => return Err(ConfigError::VersionRequested),
                "--server" => {
                    i += 1;
                    server_url = Some(next_val(args, i, "--server")?);
                }
                "--server-fingerprint" => {
                    i += 1;
                    server_fingerprint = Some(next_val(args, i, "--server-fingerprint")?);
                }
                "--enroll-token" => {
                    i += 1;
                    enroll_token = Some(next_val(args, i, "--enroll-token")?);
                }
                "--mode" => {
                    i += 1;
                    mode_str = Some(next_val(args, i, "--mode")?);
                }
                "--key-file" => {
                    i += 1;
                    key_file = PathBuf::from(next_val(args, i, "--key-file")?);
                }
                "--allowed-compose-root" => {
                    i += 1;
                    allowed_compose_roots.push(PathBuf::from(next_val(
                        args,
                        i,
                        "--allowed-compose-root",
                    )?));
                }
                other => return Err(ConfigError::UnknownArg(other.to_string())),
            }
            i += 1;
        }

        let server_url = server_url
            .filter(|s| !s.trim().is_empty())
            .ok_or(ConfigError::MissingRequired("--server / VELDECK_SERVER"))?;

        let capability_mode = match mode_str.as_deref().unwrap_or("observer") {
            "observer" => CapabilityMode::Observer,
            "container" => CapabilityMode::Container,
            "full" => CapabilityMode::Full,
            other => {
                return Err(ConfigError::InvalidValue {
                    flag: "--mode",
                    value: other.to_string(),
                });
            }
        };

        if let Some(fp) = &server_fingerprint {
            let trimmed = fp.trim();
            if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(ConfigError::InvalidValue {
                    flag: "--server-fingerprint",
                    value: "expected 64-char hex Ed25519 public key".into(),
                });
            }
        }

        Ok(Self {
            server_url,
            server_fingerprint: server_fingerprint.map(|s| s.trim().to_ascii_lowercase()),
            enroll_token: enroll_token.filter(|s| !s.trim().is_empty()),
            capability_mode,
            key_file,
            allowed_compose_roots,
        })
    }

    pub fn usage() -> &'static str {
        "Usage: veldeck-agent --server <wss://host/agent/v1/connect> [OPTIONS]\n\n\
         Options:\n\
         \x20 --server <URL>                 Control plane WebSocket URL (env: VELDECK_SERVER)\n\
         \x20 --server-fingerprint <HEX>     Expected 64-hex Ed25519 server key (env: VELDECK_SERVER_FINGERPRINT)\n\
         \x20 --enroll-token <TOKEN>         One-time enrollment token (env: VELDECK_ENROLL_TOKEN)\n\
         \x20 --mode <observer|container|full> Locally enforced capability mode [default: observer] (env: VELDECK_MODE)\n\
         \x20 --key-file <PATH>              Ed25519 identity key path [default: /var/lib/veldeck-agent/identity.key]\n\
         \x20 --allowed-compose-root <DIR>   Allowlisted directory for container mode (repeatable)\n\
         \x20 -V, --version                  Print version\n\
         \x20 -h, --help                     Print help"
    }
}

fn next_val(args: &[String], idx: usize, flag: &'static str) -> Result<String, ConfigError> {
    args.get(idx)
        .cloned()
        .ok_or(ConfigError::MissingRequired(flag))
}

/// Load a persistent 32-byte Ed25519 secret key from disk, or generate and save
/// a new one with strict `0600` permissions on Unix.
pub fn load_or_create_identity(path: &Path) -> Result<IdentityKeypair, std::io::Error> {
    if path.exists() {
        let bytes = fs::read(path)?;
        if bytes.len() != 32 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("identity key file must be 32 bytes, got {}", bytes.len()),
            ));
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

    let keypair = IdentityKeypair::generate();
    write_secret_file(path, &keypair.to_secret_bytes())?;
    Ok(keypair)
}

#[cfg(unix)]
fn write_secret_file(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

#[cfg(not(unix))]
fn write_secret_file(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    fs::write(path, bytes)
}
