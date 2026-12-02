# Veldeck

**English** | [简体中文](docs/i18n/README.zh-CN.md) | [Español](docs/i18n/README.es.md) | [日本語](docs/i18n/README.ja.md) | [Deutsch](docs/i18n/README.de.md) | [Français](docs/i18n/README.fr.md) | [Português](docs/i18n/README.pt.md) | [Русский](docs/i18n/README.ru.md) | [한국어](docs/i18n/README.ko.md) | [हिन्दी](docs/i18n/README.hi.md)

Veldeck is an ultra-lightweight Rust control plane and reverse-tunnel agent for managing Linux hosts across cloud networks, home labs, and private subnets. Run the console as a Linux web server or a Tauri 2 desktop app. Each managed host connects either via existing SSH (zero install) or via a standalone `<10 MB` static Linux agent.

**Status — Phases 1, 2 & 3 Implemented (`v0.1.0`).** The full architecture specified in [RFC-0001](docs/rfcs/RFC-0001-architecture.md) is implemented and verified end-to-end: encrypted reverse-tunnel wire protocol, standalone static musl `veldeck-agent`, unified `veldeck-server` (SQLite WAL + SSH + Agent Hub + embedded React 19 UI), declarative Docker Compose & Caddyfile workflows with Git rollback, control-plane AI Ops Copilot, SQLite WAL online backups, supervisor-backed A/B agent updates, and the Tauri 2 desktop shell.

### Measured `veldeck-agent` benchmarks (`x86_64-unknown-linux-musl`, Phases 1–3)

| Metric | Target | Measured (`v0.1.0`) |
| --- | --- | --- |
| Static musl binary size | ~5 MB | **`2.21 MiB`** (`2,315,240 bytes`, `static-pie linked, stripped`) |
| Connected idle memory (`VmRSS`) | 5–10 MB | **`1.94 MiB`** (`1,984 kB`, `RssAnon: 380 kB`, `Threads: 1`) |

## Why Veldeck?

On a 512 MB VPS, a resident panel consuming 200 MB or more leaves little room for workloads. Installing a separate panel per host also fragments logins, upgrades, and exposed ports, while a home NAS behind carrier-grade NAT (CGNAT) has no public address to expose at all.

Veldeck consolidates management into one zero-external-database control plane:

- **Zero-install SSH mode** adds no resident process to reachable hosts.
- **Ultra-lightweight agent mode** initiates an outbound TCP 443 connection from NAT/private hosts in a **`2.21 MiB` static musl binary** with **`1.94 MiB` connected idle RAM**.
- **Files remain the source of truth.** Compose stacks, reverse proxies, and systemd services keep running under their own supervisors even if Veldeck or the agent stops.

## Implemented features

- **Web server and Tauri 2 desktop console.** Deploy `veldeck-server` as a single Linux binary (embedding the React 19 web UI) or Docker container (`deploy/docker/`), or run the Tauri 2 desktop app (`apps/desktop/`) in **Local Mode** (embedded `127.0.0.1:0` engine with per-launch 256-bit Bearer token) or **Remote Client Mode** (connecting to any reachable `veldeck-server`).
- **Proxy-friendly end-to-end encrypted agent tunnel.** Agents dial out over standard one-way HTTPS/WSS (`:443`) with `25s` WebSocket keepalives so they traverse Nginx, Caddy, and Cloudflare Tunnel cleanly. Inside the WebSocket, a mutual **Noise XX (X25519)** handshake bound to long-term **Ed25519** identity keys provides end-to-end encryption, with **Yamux** multiplexing logical streams and **Protobuf (`prost`)** ensuring version-compatible RPC evolution.
- **Declarative, file-first service management.** Native files (`compose.yaml`, `Caddyfile`) are the **sole write source of truth**: edit -> live diff preview -> dry-run validate (`docker compose config` / `caddy validate`) -> optimistic-lock atomic write & local Git commit -> reload/up, plus one-click Git history rollback. The Caddy Admin API (`127.0.0.1:2019`) is strictly **read-only GET** to prevent config drift and comment loss.
- **Unified fleet overview, web terminal, and file manager.** Inspect live `/proc` metrics, open interactive PTY terminals (`xterm.js`), and edit/transfer files with SHA-256 optimistic locking across both SSH and Agent hosts from one UI.
- **Control-plane AI Ops Copilot, online backups, and A/B agent updates.** Copilot runs strictly in `veldeck-core` (never inside the agent): read-only diagnosis -> unified diff proposal -> operator approval before apply. Includes SQLite WAL online snapshots (`VACUUM INTO`) and SHA-256 verified A/B agent staging (`veldeck-agent stage-update` + `deploy/systemd/veldeck-agent-ab-switch.sh`).

## Quickstart

### 1. Build & run `veldeck-server`

```bash
# Build web console (embedded into veldeck-server at compile time)
cd apps/web && npm ci && npm run build && cd ../..

# Run control plane
VELDECK_BIND="0.0.0.0:8080" \
VELDECK_DATA_DIR="./data" \
VELDECK_PUBLIC_URL="http://localhost:8080" \
cargo run --release -p veldeck-server
```

Or deploy with Docker Compose using [deploy/docker/compose.server.yaml](deploy/docker/compose.server.yaml):

```bash
docker compose -f deploy/docker/compose.server.yaml up -d --build
```

### 2. Build & connect `veldeck-agent` (static Linux musl)

```bash
cargo build --release --target x86_64-unknown-linux-musl -p veldeck-agent

# Issue a one-time enrollment token from the web UI, then start the agent on a Linux host:
./target/x86_64-unknown-linux-musl/release/veldeck-agent \
  --server "wss://veldeck.example.com/agent/v1/connect" \
  --server-fingerprint "<64-hex-ed25519-fingerprint>" \
  --enroll-token "<one-time-token>" \
  --mode observer
```

For production systemd deployment with health-checked A/B rollback, see [deploy/systemd/veldeck-agent.service](deploy/systemd/veldeck-agent.service) and [deploy/systemd/veldeck-agent-ab-switch.sh](deploy/systemd/veldeck-agent-ab-switch.sh).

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

`NodeTransport` provides one interface for PTY sessions, file operations, command execution, Compose/Caddy workflows, and metrics. Where transports differ—such as SSH mode lacking a resident agent or restricted `sshd` disabling Unix socket forwarding—the engine falls back gracefully (e.g., on-demand `/proc` sampling over SSH exec) without requiring host-side installation.

## Agent design and security model

Although developed in a single monorepo for atomic protocol changes and aligned releases, **`veldeck-agent` is compiled and packaged completely independently** from `veldeck-server` (zero SQLite, zero Axum, zero web UI dependencies).

| Property | Implemented behavior |
| --- | --- |
| `2.21 MiB` binary | Standalone statically linked Linux `musl` binary (`opt-level="z"`, LTO, stripped). |
| `1.94 MiB` idle RAM | Single-threaded Tokio runtime, direct `/proc` metrics (no `sysinfo` process-table bloat), `nix` PTY, and on-demand streams. |
| Zero steady-state disk writes | Metrics sampled in memory while subscribed; only explicit file edits, transfers, and updates write to disk. |
| Zero inbound listening ports | Outbound WSS on TCP 443 only; traverses Nginx, Caddy, and Cloudflare Tunnel with `25s` WS keepalives. |

### Locally enforced capability modes

Each agent host selects one mode locally, and a remote control plane can never escalate beyond it:

- **`observer`**: Read-only host telemetry and read-only service status (no shell, no file writes, no mutations).
- **`container`**: Policy-scoped container management (Compose lifecycle, logs, and inspection restricted to locally allowlisted directories). Raw `/var/run/docker.sock` forwarding is **never** permitted in this mode because raw Docker socket access is root-equivalent; `privileged: true`, `pid: host`, `network_mode: host`, and sensitive host bind mounts are rejected by static policy validation.
- **`full`**: Complete host administration, including interactive PTY, file transfers, native config editing (`Caddyfile`, Compose), and privileged runtime access (explicitly acknowledged as root-equivalent for the host Docker daemon).

### Supply-chain trust & zero telemetry

- **Zero telemetry**: Neither `veldeck-server` nor `veldeck-agent` sends analytics or phone-home traffic.
- **Verifiable releases**: [release.yml](.github/workflows/release.yml) publishes `SHA256SUMS` and GitHub Artifact Attestations (`actions/attest-build-provenance@v2` SLSA provenance) for independent or unified release tags (`v*`, `agent-v*`, `server-v*`). See [SECURITY.md](SECURITY.md).

## Network topology and NAT boundary

Veldeck solves **one-sided NAT** (managed hosts behind NAT/CGNAT with zero open inbound ports) via outbound WSS :443 reverse tunnels. It intentionally avoids embedded P2P UDP hole punching and public relay infrastructure to keep the agent ultra-small and maintain deterministic TCP 443 reliability.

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
│   ├── veldeck-wire/       # Noise XX + Ed25519 binding + Yamux + WS bridge (zero DB/web deps)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, encrypted vault, AI Copilot
│   ├── veldeck-server/     # Axum web control plane (embeds apps/web static assets)
│   └── veldeck-agent/      # 2.21 MiB static musl Linux agent (depends only on proto + wire)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Tauri 2 shell (Local mode embeds 127.0.0.1:0 Axum)
├── deploy/
│   ├── docker/             # Dockerfile.server & compose.server.yaml
│   └── systemd/            # veldeck-agent.service & A/B atomic rollback switcher
└── docs/                   # RFCs and 9 localized READMEs
~~~

| Layer | Stack |
| --- | --- |
| Wire protocol | Standard WSS `:443` + `snow` (`Noise_XX_25519_ChaChaPoly_BLAKE2s`) + `ed25519-dalek` + `yamux` + `prost` (Protobuf) |
| Control plane | Rust, Axum 0.8, `sqlx` (bundled SQLite WAL + `VACUUM INTO` backups), `russh`, Argon2id + XChaCha20-Poly1305 |
| Agent | Rust (`musl`), single-threaded Tokio, `rustls` (`ring`), `nix` PTY, direct `/proc` parser, zero-dep CLI/HTTP probe |
| Desktop & UI | Tauri 2, React 19, TypeScript, Vite, Tailwind CSS v4, `@xterm/xterm` |

## Roadmap

| Phase | Scope | Status |
| --- | --- | --- |
| 1 | Wire protocol (`veldeck-proto` + `veldeck-wire`), standalone `veldeck-agent` & `veldeck-server`, SSH & Agent transports, interactive PTY, file transfer, on-demand metrics, and real size/RSS benchmarks. | **Implemented** |
| 2 | Declarative Docker Compose and Caddyfile workflows (edit, diff preview, dry-run validation, optimistic-lock atomic writes, Git history/rollback) plus read-only runtime status inspection. | **Implemented** |
| 3 | Tauri 2 desktop app (Local & Remote modes), control-plane AI Ops Copilot, SQLite WAL online backups, Docker/systemd deployment, SLSA release pipeline, and supervisor-backed A/B agent updates. | **Implemented** |

## License

[Apache License 2.0](LICENSE)
