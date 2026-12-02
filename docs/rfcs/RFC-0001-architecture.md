# RFC-0001: Veldeck Architecture & Engineering Specification

> **Status**: Finalized for Phase 1 Kickoff
> **Repository**: `github.com/veldeck/veldeck` (Monorepo producing independent `veldeck-server`, `veldeck-agent`, and `Veldeck` desktop binaries)

---

## 1. Repository & Crate Isolation Architecture

Veldeck uses a single Cargo workspace so wire protocol changes, server logic, agent logic, and end-to-end integration tests evolve atomically under aligned release tags (`vX.Y.Z`, with optional independent release tags `agent-v*` / `server-v*`).

Strict crate boundaries guarantee that **`veldeck-agent` never pulls in SQLite, Axum, `russh`, or web UI dependencies**:

```text
veldeck-proto   (prost Protobuf schemas; forward/backward compatible)
      │
      ▼
veldeck-wire    (Noise XX + Ed25519 identity binding + Yamux adapter; zero DB/web deps)
    /   \
   ▼     ▼
veldeck-agent                      veldeck-core (SQLite WAL, russh, NodeTransport, crypto vault)
(~5 MB static musl binary)               │
                                         ▼
                                  veldeck-server / desktop (Axum + embedded Vite UI / Tauri 2)
```

- **Path-filtered CI**: GitHub Actions triggers agent builds only when `veldeck-proto`, `veldeck-wire`, or `veldeck-agent` change, and server/web builds only when server/core/web files change.
- **Release verification**: CI publishes `SHA256SUMS` and GitHub Artifact Attestations (SLSA provenance) for every release binary, plus automated size (`<= 5.5 MB`) and idle RSS (`<= 10 MB`) gates for `veldeck-agent`.

---

## 2. Wire Protocol v1 (Agent <-> Control Plane)

### 2.1 Transport & Proxy Compatibility

- Outer transport is standard **one-way HTTPS/WSS on TCP 443** so Nginx, Caddy, Cloudflare Tunnel, and corporate HTTP proxies forward traffic without TLS termination conflicts.
- Transport-layer mTLS is **not** required (available only as an optional hardening toggle on direct private links).
- **Single-layer keepalive**: Only the WebSocket layer sends `Ping/Pong` frames every **25 seconds** (safely under Nginx's 60s and Cloudflare's 100s idle timeouts). Two missed pongs (50s) trigger disconnect and exponential backoff reconnect (`1s -> 2s -> 4s ... max 30s` with jitter).

### 2.2 Cryptography: Separate Ed25519 Identity & X25519 Noise Handshake

Noise performs Diffie-Hellman on **X25519** (Montgomery curve), whereas long-term node identities use **Ed25519** (Twisted Edwards curve). Keys are strictly separated to avoid cross-protocol and key-reuse vulnerabilities:

1. Control plane and each agent persist their own long-term **Ed25519 identity keypair** (`0600` permissions).
2. On every WebSocket session, both sides generate fresh ephemeral/session **X25519** keys and run **`Noise_XX_25519_ChaChaPoly_BLAKE2s`** (`snow` crate with `ring` or pure-Rust backend), providing forward secrecy.
3. Inside the encrypted Noise XX handshake payload, each peer transmits:
   - Its 32-byte `ed25519_public_key`
   - A domain-separated binding signature: `Ed25519::sign(ed25519_sk, b"veldeck-noise-v1:" || local_noise_x25519_pk)`
   - Protocol version and (from agent) locally enforced `capability_mode` (`observer` | `container` | `full`).
4. Both peers verify the signature and authenticate the peer's Ed25519 public key before entering Noise Transport AEAD mode.

### 2.3 Onboarding / Enrollment Flow

No global shared passkeys:

1. Admin creates a short-lived, single-use `enrollment_token` (default TTL 15 min) in Deck; UI renders a version-pinned install snippet containing the `wss://` URL, `server_ed25519_fingerprint`, and `enrollment_token`.
2. On first boot, `veldeck-agent` generates its Ed25519 identity keypair, dials out, completes Noise XX, verifies the server's Ed25519 key matches `server_ed25519_fingerprint` (anti-MITM), and sends `EnrollRequest`.
3. `veldeck-server` validates and consumes the token, stores the agent's Ed25519 public key in `nodes`, and returns `node_id`.
4. All subsequent reconnects authenticate purely via mutual Ed25519 public-key allowlists.

### 2.4 Multiplexing & Serialization

- **Stream Multiplexer**: Audited **`yamux`** running inside the Noise-encrypted WebSocket byte stream, configured defensively:
  - Disable Yamux active pings (rely exclusively on outer 25s WS Ping/Pong to avoid symmetric-backpressure `pending_read_frame` deadlocks).
  - Cap `max_num_streams` and per-stream receive window (`256 KiB`) to bound memory and prevent allocation exhaustion.
  - Enforce bounded channels (zero unbounded `mpsc`) and 16 KiB chunking with cooperative yielding on bulk file transfers so interactive PTY streams remain responsive.
- **RPC Serialization**: **Protobuf (`prost`)** for Agent <-> Server RPC messages, ensuring minimal wire overhead and native numeric-tag forward/backward compatibility across rolling upgrades.

---

## 3. `NodeTransport` Abstraction & Degradation Matrix

| Capability | Agent Mode (`veldeck-agent`) | SSH Mode (`russh` + `russh-sftp` + `russh-config`) |
| --- | --- | --- |
| Host footprint | ~5 MB static musl binary | Zero installation |
| NAT traversal | Outbound WSS `:443` (one-sided NAT) | Direct / LAN / VPN / ProxyJump |
| Metrics | Direct `/proc` + `statvfs` in-memory sampling while subscribed | On-demand `/proc` + `df` snapshot via multiplexed SSH exec |
| Interactive PTY | `nix::pty::openpty` + `tokio::io::unix::AsyncFd` | Native `russh` PTY channel + `window_change` |
| Files | Chunked RPC + SHA-256 + atomic rename | `russh-sftp` v3 + temp-file atomic rename |
| Permissions | Locally enforced `observer` / `container` / `full` | Standard Linux SSH user permissions |
| Caddy inspection | Read-only local `localhost:2019` queries | `direct-streamlocal`/local forward if allowed; fallback to file + `systemctl status` |

---

## 4. Agent Resource & Security Guardrails

- **Runtime**: `tokio` with minimal features and **`flavor = "current_thread"` or `worker_threads = 1`** to avoid per-core thread stack RSS inflation on high-core hosts.
- **Dependencies**: `rustls` (`ring`), `tokio-tungstenite`, `snow`, `ed25519-dalek`, `yamux`, `prost`, `nix`, and a custom zero-bloat `/proc` parser (explicitly avoiding `sysinfo` and `portable-pty`).
- **Release profile**: `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`.
- **`container` mode policy filter**:
  - Never proxies raw `/var/run/docker.sock` (root-equivalent).
  - Restricts Compose operations to `canonicalize()`-verified paths under locally configured `allowed_compose_roots`.
  - Allowlists safe subcommands (`ps`, `logs`, `pull`, `up -d`, `down`, `restart`, `config`).
  - Rejects Compose files introducing `privileged: true`, `pid: host`, `network_mode: host`, or mounts targeting sensitive host paths (`/`, `/etc`, `/root`, `/var/run/docker.sock`) unless explicitly running under an isolated rootless runtime.

---

## 5. Control Plane Storage (SQLite WAL) & Credential Security

- **Driver**: `sqlx` (`sqlite` bundled) with `max_connections(1)` writer pool, `PRAGMA journal_mode = WAL;`, `PRAGMA synchronous = NORMAL;`, `PRAGMA foreign_keys = ON;`, `PRAGMA busy_timeout = 5000;`.
- **Encryption at rest**: SSH private keys/passwords and server Ed25519 private keys are encrypted with **XChaCha20-Poly1305**; master key comes from `VELDECK_MASTER_KEY` (Linux server) or OS Keyring (Tauri desktop). User passwords use **Argon2id**.

### Core Tables

- `users (id, username, password_hash, role, created_at)`
- `sessions (id, user_id, token_hash, expires_at, created_at)`
- `nodes (id, name, transport_mode, status, capability_mode, agent_ed25519_pk, ssh_host, ssh_port, ssh_user, ssh_host_key_fp, os_info, agent_version, last_seen_at, created_at, updated_at)`
- `ssh_credentials (node_id, auth_type, encrypted_secret, nonce, updated_at)`
- `enrollment_tokens (id, token_hash, label, created_by, expires_at, consumed_at, consumed_node_id)`
- `node_tags (node_id, tag)`
- `audit_logs (id, actor_user_id, node_id, action, target_path, result, summary, created_at)`

---

## 6. Control Plane API & Unified Desktop/Web UI

- **Web Server mode**: `veldeck-server` embeds compiled `apps/web` assets via `rust-embed` and authenticates users with `HttpOnly; Secure; SameSite=Strict` session cookies + Origin checks.
- **Tauri 2 Desktop mode**:
  - **Local Mode**: Spawns the identical Axum router on `127.0.0.1:0` with a startup-generated 256-bit Bearer token injected into the webview—zero duplicated UI code and zero Tauri IPC bottlenecks for `xterm.js` WebSocket streams.
  - **Remote Client Mode**: Switches frontend base URL to any remote `https://deck.example.com`.
- **Frontend stack**: React 19 + TypeScript + Vite + Tailwind CSS v4 + `@xterm/xterm` + CodeMirror 6.
- **Core API endpoints**:
  - `GET /agent/v1/connect` (WSS reverse tunnel)
  - `POST /api/v1/auth/login`, `POST /api/v1/auth/logout`
  - `GET /api/v1/nodes`, `POST /api/v1/nodes/ssh`, `POST /api/v1/enroll-tokens`, `DELETE /api/v1/nodes/{id}`
  - `GET /api/v1/nodes/{id}/metrics`, `WS /api/v1/nodes/{id}/metrics/stream`
  - `WS /api/v1/nodes/{id}/pty`
  - `GET /api/v1/nodes/{id}/files`, `PUT /api/v1/nodes/{id}/files` (optimistic-lock `expected_sha256` -> `409 FILE_CONFLICT`)
  - `POST /api/v1/nodes/{id}/compose/{action}`, `POST /api/v1/nodes/{id}/caddy/apply`, `GET /api/v1/nodes/{id}/caddy/status` (Phase 2)
  - `GET /api/v1/audit-logs`

---

## 7. Declarative File Change Loop (Phase 2)

1. Read native host file + record `expected_sha256`.
2. Operator edits and reviews diff in UI.
3. Write temporary sibling file and run native dry-run validator (`docker compose -f <tmp> config -q` or `caddy validate --config <tmp> --adapter caddyfile`).
4. Verify target file hash still matches `expected_sha256`, then atomically `rename()`.
5. Commit snapshot in local Git repo (if enabled) -> trigger reload (`caddy reload` / `docker compose up -d`) -> append `audit_logs`.

---

## 8. Phase 1 Milestones

- **M1**: Cargo workspace (`veldeck-proto`, `veldeck-wire`), Noise XX + Ed25519 binding handshake, defensive Yamux framing, unit & integration tests.
- **M2**: Standalone `veldeck-agent` (static musl build, enrollment, 25s WS keepalive, `/proc` metrics, `nix` PTY, chunked files, capability enforcement) meeting `<= 5.5 MB` binary & `<= 10 MB` idle RSS.
- **M3**: `veldeck-server` (SQLite WAL, encrypted credentials, Axum API, Agent Tunnel Hub, `russh` + `russh-sftp`).
- **M4**: Shared React 19 Web UI (auth, fleet list, enrollment snippet generator, live metrics, `xterm.js` PTY, file browser) verified behind Nginx and Cloudflare Tunnel.
- **M5**: Security boundary tests, SLSA provenance GitHub Actions release workflow, and published real-world benchmarks.
