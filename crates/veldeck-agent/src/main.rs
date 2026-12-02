use std::process::ExitCode;

use veldeck_agent::config::{AgentConfig, ConfigError, load_or_create_identity};
use veldeck_agent::session::run_agent_loop;

// Single-threaded Tokio runtime prevents per-core worker stack bloat on high-core hosts,
// keeping idle VmRSS well under the 10 MB budget.
#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let _ = rustls::crypto::ring::default_provider().install_default();

    let config = match AgentConfig::from_args_and_env() {
        Ok(cfg) => cfg,
        Err(ConfigError::HelpRequested) => {
            println!("{}", AgentConfig::usage());
            return ExitCode::SUCCESS;
        }
        Err(ConfigError::VersionRequested) => {
            println!("veldeck-agent {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("error: {e}\n\n{}", AgentConfig::usage());
            return ExitCode::from(2);
        }
    };

    let identity = match load_or_create_identity(&config.key_file) {
        Ok(id) => id,
        Err(e) => {
            eprintln!(
                "error: failed to load or create identity key at {}: {e}",
                config.key_file.display()
            );
            return ExitCode::FAILURE;
        }
    };

    eprintln!(
        "[veldeck-agent] starting v{} (id={}, mode={:?}, target={})",
        env!("CARGO_PKG_VERSION"),
        identity.public_key(),
        config.capability_mode,
        config.server_url
    );

    run_agent_loop(config, identity, shutdown_signal()).await;
    ExitCode::SUCCESS
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = signal(SignalKind::terminate()).expect("install SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = sigterm.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
