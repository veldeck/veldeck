use veldeck_proto::v1::{CapabilityMode, ErrorResponse, StreamKind};

/// Strictly enforce locally configured capability boundaries.
/// A remote control plane can never escalate beyond the agent's local mode.
pub fn is_stream_allowed(mode: CapabilityMode, kind: StreamKind) -> bool {
    match mode {
        CapabilityMode::Observer => matches!(
            kind,
            StreamKind::Control | StreamKind::Metrics | StreamKind::CaddyRo
        ),
        CapabilityMode::Container => matches!(
            kind,
            StreamKind::Control | StreamKind::Metrics | StreamKind::CaddyRo | StreamKind::Compose
        ),
        CapabilityMode::Full => !matches!(kind, StreamKind::Unspecified),
        CapabilityMode::Unspecified => false,
    }
}

pub fn capability_denied_error(mode: CapabilityMode, kind: StreamKind) -> ErrorResponse {
    ErrorResponse {
        code: "CAPABILITY_DENIED".into(),
        message: format!("stream {kind:?} is not permitted under local capability mode {mode:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observer_blocks_pty_files_and_compose() {
        assert!(is_stream_allowed(
            CapabilityMode::Observer,
            StreamKind::Metrics
        ));
        assert!(is_stream_allowed(
            CapabilityMode::Observer,
            StreamKind::CaddyRo
        ));
        assert!(!is_stream_allowed(
            CapabilityMode::Observer,
            StreamKind::Pty
        ));
        assert!(!is_stream_allowed(
            CapabilityMode::Observer,
            StreamKind::File
        ));
        assert!(!is_stream_allowed(
            CapabilityMode::Observer,
            StreamKind::Compose
        ));
    }

    #[test]
    fn container_allows_compose_but_blocks_pty_and_files() {
        assert!(is_stream_allowed(
            CapabilityMode::Container,
            StreamKind::Compose
        ));
        assert!(is_stream_allowed(
            CapabilityMode::Container,
            StreamKind::Metrics
        ));
        assert!(!is_stream_allowed(
            CapabilityMode::Container,
            StreamKind::Pty
        ));
        assert!(!is_stream_allowed(
            CapabilityMode::Container,
            StreamKind::File
        ));
    }

    #[test]
    fn full_allows_all_valid_streams() {
        assert!(is_stream_allowed(CapabilityMode::Full, StreamKind::Pty));
        assert!(is_stream_allowed(CapabilityMode::Full, StreamKind::File));
        assert!(is_stream_allowed(CapabilityMode::Full, StreamKind::Compose));
        assert!(!is_stream_allowed(
            CapabilityMode::Full,
            StreamKind::Unspecified
        ));
    }
}
