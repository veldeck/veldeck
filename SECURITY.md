# Security Policy

## Security Model Overview

Veldeck is designed to manage Linux hosts with minimal attack surface and clear trust boundaries:

- **End-to-end authenticated transport.** Agent connections use standard one-way HTTPS/WSS (`:443`) on the outside for proxy compatibility, paired with a mutual **Noise XX (X25519)** handshake bound to long-term **Ed25519** identity keys inside the WebSocket. Edge proxies such as Nginx, Caddy, and Cloudflare Tunnel cannot read or tamper with terminal, file, or RPC payloads.
- **Locally enforced capability modes.** Each agent host explicitly selects `observer`, `container`, or `full` locally. The remote control plane cannot escalate a node beyond its local mode.
- **Docker socket boundary.** Raw `/var/run/docker.sock` access is root-equivalent on Linux and is never forwarded in `container` mode. `container` mode enforces an internal allowlist policy (scoped Compose project directories, blocking `--privileged` and sensitive host bind mounts).
- **Zero telemetry.** Neither `veldeck-server` nor `veldeck-agent` phones home or collects anonymous usage telemetry.
- **Verifiable builds.** Official release binaries are planned to ship with `SHA256SUMS` and GitHub Artifact Attestations (SLSA provenance) so operators can verify artifacts before deployment.

## Reporting a Vulnerability

Please **do not** report security vulnerabilities through public GitHub issues.

Instead, report vulnerabilities privately via GitHub Security Advisories on [veldeck/veldeck](https://github.com/veldeck/veldeck/security/advisories/new). Include:

1. Affected component (`veldeck-server`, `veldeck-agent`, `veldeck-wire`, desktop app, or web UI) and version/commit.
2. Clear reproduction steps or proof-of-concept.
3. Estimated impact and any suggested mitigation.

We aim to acknowledge reports within 72 hours and coordinate a fix before public disclosure.
