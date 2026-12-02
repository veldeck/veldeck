# Veldeck

**English** | [简体中文](docs/i18n/README.zh-CN.md) | [Español](docs/i18n/README.es.md) | [日本語](docs/i18n/README.ja.md) | [Deutsch](docs/i18n/README.de.md) | [Français](docs/i18n/README.fr.md) | [Português](docs/i18n/README.pt.md) | [Русский](docs/i18n/README.ru.md) | [한국어](docs/i18n/README.ko.md) | [हिन्दी](docs/i18n/README.hi.md)

Veldeck is an ultra-lightweight Rust control plane and reverse-tunnel agent for managing Linux hosts across cloud networks, home labs, and private subnets. Run the console as a Linux web server or a Tauri 2 desktop app. Each managed host connects either via existing SSH (zero install) or via a standalone `<10 MB` static Linux agent.

**Status — Phase 1 Implemented (`v0.1.0-dev`).** The wire protocol (`veldeck-proto` + `veldeck-wire`), standalone `veldeck-agent`, control plane `veldeck-server` (SQLite WAL + SSH + Agent Hub), and embedded React 19 + `xterm.js` web UI are implemented and verified end-to-end. Architecture specification: [RFC-0001](docs/rfcs/RFC-0001-architecture.md).

### Measured `veldeck-agent` benchmarks (`x86_64-unknown-linux-musl`)

| Metric | Target | Measured (`v0.1.0`) |
| --- | --- | --- |
| Static musl binary size | ~5 MB | **`2.12 MiB`** (`2,225,128 bytes`, `static-pie linked, stripped`) |
| Idle memory (`VmRSS`) | 5–10 MB | **`1.77 MiB`** (`1,808 kB`, `RssAnon: 204 kB`, `Threads: 1`) |

## Why Veldeck?

On a 512 MB VPS, a resident panel consuming 200 MB or more leaves little room for workloads. Installing a separate panel per host also fragments logins, upgrades, and exposed ports, while a home NAS behind carrier-grade NAT (CGNAT) has no public address to expose at all.

Veldeck consolidates management into one zero-external-database control plane:

- **Zero-install SSH mode** adds no resident process to reachable hosts.
- **Ultra-lightweight agent mode** initiates an outbound TCP 443 connection from NAT/private hosts and targets a **~5 MB static musl binary** with **5–10 MB idle RAM**.
- **Files remain the source of truth.** Compose stacks, reverse proxies, and systemd services keep running under their own supervisors even if Veldeck or the agent stops.

## Key features under design

- **Web server and Tauri 2 desktop console.** Deploy `veldeck-server` as a single Linux binary (embedding the web UI) or Docker container, or run the Tauri 2 desktop app on Windows, macOS, or Linux in **Local Mode** (embedded engine for direct SSH and LAN/VPN hosts) or **Remote Client Mode** (connecting to a reachable `veldeck-server`).
- **Proxy-friendly end-to-end encrypted agent tunnel.** Agents dial out over standard one-way HTTPS/WSS (`:443`) with `<30s` WebSocket keepalives so they traverse Nginx, Caddy, and Cloudflare Tunnel cleanly. Inside the WebSocket, a mutual **Noise XX (X25519)** handshake bound to long-term **Ed25519** identity keys provides end-to-end encryption, with **Yamux** multiplexing logical streams and **Protobuf (`prost`)** ensuring version-compatible RPC evolution.
- **Declarative, file-first service management.** Native files (`compose.yaml`, `Caddyfile` / Nginx configs, `systemd` units) are the **sole write source of truth**: edit -> preview diff -> dry-run validate (`caddy validate` / `docker compose config`) -> optimistic-lock atomic write & Git commit -> reload. Runtime interfaces like the Caddy Admin API are strictly **read-only** to prevent config drift and comment loss.
- **Unified fleet overview, web terminal, and file manager.** Inspect live metrics, open interactive PTY terminals (`xterm.js`), and transfer files across both SSH and Agent hosts from one UI.
- **AI Ops Copilot (Phase 3).** Runs strictly in the control plane (never inside the agent): starts with read-only diagnostics, presents proposed changes and diffs, and waits for operator approval within the node's local permissions.

## Architecture overview

~~~text
 Tauri 2 Desktop App (Local / Remote)      Linux Web Server (single binary / Docker)
 Windows / macOS / Linux                   Browser over HTTPS (direct / Nginx / CF Tunnel)
             |                                               |
             +---------------- Shared Web UI ----------------+
                                    |
                             Rust Core Engine
                                    |
                              NodeTransport
                          /                   \
                 SSH via russh           Reverse-tunnel listener
                       |                  ^  WSS :443 -> Noise XX/Ed25519 -> Yamux -> Protobuf
                       v                  |  initiated outbound by agent
                   SSH Host             veldeck-agent on NAT / private Linux host
~~~

`NodeTransport` provides one interface for PTY sessions, file operations, command execution, and metrics. Where transports differ—such as SSH mode lacking a resident agent or restricted `sshd` disabling Unix socket forwarding—the engine falls back gracefully (e.g., on-demand `/proc` sampling over SSH exec) without requiring host-side installation.

## Agent design targets and security model

Although developed in a single monorepo for atomic protocol changes and aligned releases, **`veldeck-agent` is compiled and packaged completely independently** from `veldeck-server` (zero SQLite, zero Axum, zero web UI dependencies).

| Target | Expected behavior |
| --- | --- |
| ~5 MB binary | Standalone statically linked Linux `musl` binary (`opt-level="z"`, LTO, stripped). |
| 5–10 MB idle RAM | Bounded async worker threads, direct `/proc` metrics (no `sysinfo` process-table bloat), `nix` PTY, and on-demand streams. |
| Zero steady-state disk writes | Metrics sampled in memory while subscribed; only explicit file edits, transfers, and updates write to disk. |
| Zero inbound listening ports | Outbound WSS on TCP 443 only; traverses Nginx, Caddy, and Cloudflare Tunnel with `25s` WS keepalives. |

### Locally enforced capability modes

Each agent host selects one mode locally, and a remote control plane can never escalate beyond it:

- **`observer`**: Read-only host telemetry and read-only service status (no shell, no file writes, no mutations).
- **`container`**: Policy-scoped container management (Compose lifecycle, logs, and inspection restricted to locally allowlisted directories). Raw `/var/run/docker.sock` forwarding is **never** permitted in this mode because raw Docker socket access is root-equivalent; `--privileged` and sensitive host bind mounts are blocked unless explicitly using an isolated rootless runtime.
- **`full`**: Complete host administration, including interactive PTY, file transfers, native config editing, and privileged runtime access (explicitly acknowledged as root-equivalent for the host Docker daemon).

### Supply-chain trust & zero telemetry

- **Zero telemetry**: Neither `veldeck-server` nor `veldeck-agent` sends analytics or phone-home traffic.
- **Verifiable releases**: Official builds will publish `SHA256SUMS` and GitHub Artifact Attestations (SLSA provenance) alongside container images on GHCR. See [SECURITY.md](SECURITY.md).

## Network topology and NAT boundary

Veldeck solves **one-sided NAT** (managed hosts behind NAT/CGNAT with zero open inbound ports) via outbound WSS :443 reverse tunnels. It intentionally avoids embedded P2P UDP hole punching and public relay infrastructure to keep the agent near ~5 MB and maintain deterministic TCP 443 reliability.

| Topology | How it connects |
| --- | --- |
| **Public control plane + NAT nodes** | Deploy `veldeck-server` on any reachable VPS; NAT agents dial out over WSS :443. |
| **Private LAN / Overlay VPN (Tailscale, ZeroTier)** | Run the desktop app or local server inside your private network; connect via SSH or agent over private IPs. |
| **Fully private control plane + remote NAT nodes** | Expose a private control plane via **Cloudflare Tunnel** or `frp`. Application-layer Noise/Ed25519 E2EE ensures edge proxies cannot read terminal or file traffic. |

## Repository layout and tech stack

~~~text
veldeck/
├── Cargo.toml              # Rust workspace root (independent server & agent builds)
├── crates/
│   ├── veldeck-proto/      # Protobuf (.proto) schemas and shared wire types
│   ├── veldeck-wire/       # Noise XX + Ed25519 binding + Yamux framing (zero DB/web deps)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, encrypted credentials
│   ├── veldeck-server/     # Axum web control plane (embeds apps/web static assets)
│   └── veldeck-agent/      # ~5 MB static musl Linux agent (depends only on proto + wire)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Tauri 2 shell (Local mode embeds 127.0.0.1:0 Axum)
└── docs/                   # RFCs and localized READMEs
~~~

| Layer | Planned stack |
| --- | --- |
| Wire protocol | Standard WSS `:443` + `snow` (`Noise_XX_25519_ChaChaPoly_BLAKE2s`) + `ed25519-dalek` + `yamux` + `prost` (Protobuf) |
| Control plane | Rust, Axum, `sqlx` (bundled SQLite in WAL mode), `russh` + `russh-sftp` + `russh-config`, Argon2id + XChaCha20-Poly1305 |
| Agent | Rust (`musl`), minimal Tokio, `rustls` (`ring`), `nix` PTY, direct `/proc` parser |
| Desktop & UI | Tauri 2, React 19, TypeScript, Vite, Tailwind CSS v4, `@xterm/xterm`, CodeMirror 6 |

## Roadmap

| Phase | Planned scope |
| --- | --- |
| 1 | Wire protocol (`veldeck-proto` + `veldeck-wire`), standalone `veldeck-agent` & `veldeck-server`, SSH & Agent transports, interactive PTY, file transfer, on-demand metrics, and real size/RSS benchmarks. |
| 2 | Declarative Docker Compose and Caddyfile workflows (edit, diff preview, dry-run validation, optimistic-lock atomic writes, Git history/rollback) plus read-only runtime status inspection. |
| 3 | Tauri 2 desktop app (Local & Remote modes), AI Ops Copilot, backup workflows, and supervisor-backed A/B agent updates. |

## License

[Apache License 2.0](LICENSE)
