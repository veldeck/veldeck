use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("validation error: {0}")]
    Validation(String),

    #[error("unauthorized: {0}")]
    Unauthorized(String),

    #[error("forbidden: {0}")]
    Forbidden(String),

    #[error("capability denied: {0}")]
    CapabilityDenied(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("conflict: {0}")]
    Conflict(String),

    #[error("node offline: {0}")]
    NodeOffline(String),

    #[error("upstream transport error: {0}")]
    Upstream(String),

    #[error("crypto error: {0}")]
    Crypto(String),

    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),

    #[error("migration error: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),

    #[error("wire error: {0}")]
    Wire(#[from] veldeck_wire::WireError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl CoreError {
    /// Stable machine-readable error code for API responses (never leaks SQL/internals).
    pub fn api_code(&self) -> &'static str {
        match self {
            Self::Validation(_) => "VALIDATION_ERROR",
            Self::Unauthorized(_) => "UNAUTHORIZED",
            Self::Forbidden(_) => "FORBIDDEN",
            Self::CapabilityDenied(_) => "CAPABILITY_DENIED",
            Self::NotFound(_) => "NOT_FOUND",
            Self::Conflict(_) => "CONFLICT",
            Self::NodeOffline(_) => "NODE_OFFLINE",
            Self::Upstream(_) | Self::Wire(_) => "UPSTREAM_ERROR",
            Self::Crypto(_) | Self::Database(_) | Self::Migration(_) | Self::Io(_) => {
                "INTERNAL_ERROR"
            }
        }
    }

    /// Safe client-facing error message (sanitized for internal DB/crypto faults).
    pub fn public_message(&self) -> String {
        match self {
            Self::Database(_) | Self::Migration(_) | Self::Crypto(_) | Self::Io(_) => {
                "an internal server error occurred".into()
            }
            other => other.to_string(),
        }
    }
}
