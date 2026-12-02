# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | [日本語](README.ja.md) | **Deutsch** | [Français](README.fr.md) | [Português](README.pt.md) | [Русский](README.ru.md) | [한국어](README.ko.md) | [हिन्दी](README.hi.md)

Veldeck ist eine ultraleichte Rust Control Plane samt Reverse-Tunnel-Agent zur Verwaltung von Linux-Hosts in Cloud-Netzwerken, Homelabs und privaten Subnetzen. Betreibe die Konsole als Linux-Webserver oder als Tauri-2-Desktop-App. Jeder verwaltete Host verbindet sich entweder über bestehendes SSH (Zero-Install) oder über einen eigenständigen statischen Linux-Agent unter `<10 MB`.

**Status — Phasen 1, 2 & 3 implementiert (`v0.1.0`).** Die gesamte Architektur aus [RFC-0001](../rfcs/RFC-0001-architecture.md) ist vollständig implementiert und End-to-End verifiziert: verschlüsseltes Reverse-Tunnel-Protokoll, eigenständiger statischer musl-`veldeck-agent`, einheitlicher `veldeck-server` (SQLite WAL + SSH + Agent Hub + eingebettete React-19-UI), deklarative Docker-Compose- & Caddyfile-Workflows mit Git-Rollback, Control-Plane AI Ops Copilot, SQLite-WAL-Online-Backups, Supervisor-gestützte A/B-Updates und die Tauri-2-Desktop-Shell.

### Gemessene `veldeck-agent`-Benchmarks (`x86_64-unknown-linux-musl`, Phasen 1–3)

| Metrik | Ziel | Gemessen (`v0.1.0`) |
| --- | --- | --- |
| Statische musl-Binary-Größe | ~5 MB | **`2.21 MiB`** (`2,315,240 bytes`, `static-pie linked, stripped`) |
| Verbundener Idle-Speicher (`VmRSS`) | 5–10 MB | **`1.94 MiB`** (`1,984 kB`, `RssAnon: 380 kB`, `Threads: 1`) |

## Warum Veldeck?

Auf einem 512-MB-VPS lässt ein dauerhaft laufendes Panel mit 200 MB+ RAM kaum Raum für Workloads. Ein separates Panel pro Server zersplittert Logins, Updates und offene Ports, und ein Heim-NAS hinter CGNAT hat oft nicht einmal eine öffentliche IP.

Veldeck bündelt alles in einer Control Plane ohne externe Datenbank:

- **Zero-Install-SSH-Modus**: kein residenter Prozess auf erreichbaren Hosts.
- **Ultraleichter Agent-Modus**: ausgehende TCP-443-Verbindung von NAT-/Privat-Hosts in einer **`2.21 MiB` statischen musl-Binary** mit **`1.94 MiB` Idle-RAM**.
- **Dateien bleiben Source of Truth**: Compose-Stacks, Reverse-Proxys und systemd-Dienste laufen unter ihren eigenen Supervisoren weiter, auch wenn Veldeck oder der Agent stoppt.

## Implementierte Kernfunktionen

- **Linux-Webserver & Tauri-2-Desktop-Konsole.** Betreibe `veldeck-server` als einzelne Linux-Binary (inkl. eingebetteter React-19-UI) oder Docker-Container (`deploy/docker/`) oder nutze die Tauri-2-Desktop-App (`apps/desktop/`) im **Local Mode** (eingebettete `127.0.0.1:0`-Engine mit 256-Bit-Bearer-Token pro Start) oder **Remote Client Mode**.
- **Proxy-kompatibler Ende-zu-Ende-verschlüsselter Agent-Tunnel.** Agents verbinden sich ausgehend über Standard-HTTPS/WSS (`:443`) mit `25s`-Keepalives durch Nginx, Caddy und Cloudflare Tunnel. Innerhalb des WebSockets sorgt ein gegenseitiger **Noise-XX-(X25519)-Handshake** mit **Ed25519**-Identitätsbindung für E2EE; **Yamux** multiplext Streams und **Protobuf (`prost`)** sichert Kompatibilität.
- **Deklaratives, dateibasiertes Dienstmanagement.** Native Dateien (`compose.yaml`, `Caddyfile`) sind die **alleinige schreibende Source of Truth**: Bearbeiten -> Live-Diff -> Validierung (`docker compose config` / `caddy validate`) -> atomares Schreiben mit Optimistic-Lock & Git-Commit -> Reload/Up sowie 1-Klick-Git-Rollback. Die Caddy Admin API (`127.0.0.1:2019`) ist strikt **Nur-Lese-GET**.
- **Einheitliche Flottenübersicht, Web-Terminal & Dateimanager.** Live-`/proc`-Metriken, interaktive PTY-Terminals (`xterm.js`) und Dateibearbeitung mit SHA-256-Optimistic-Lock für SSH- und Agent-Hosts.
- **AI Ops Copilot, Online-Backups & A/B-Updates.** Copilot läuft ausschließlich in `veldeck-core` (nie im Agent): schreibgeschützte Diagnose -> Diff-Vorschlag -> Freigabe. Inklusive SQLite-WAL-Snapshots (`VACUUM INTO`) und SHA-256-verifiziertem A/B-Staging (`veldeck-agent stage-update` + [veldeck-agent-ab-switch.sh](../../deploy/systemd/veldeck-agent-ab-switch.sh)).

## Schnellstart

```bash
# 1. Web-UI bauen & veldeck-server starten
cd apps/web && npm ci && npm run build && cd ../..
VELDECK_BIND="0.0.0.0:8080" VELDECK_DATA_DIR="./data" VELDECK_PUBLIC_URL="http://localhost:8080" \
  cargo run --release -p veldeck-server

# Oder per Docker Compose starten:
docker compose -f deploy/docker/compose.server.yaml up -d --build

# 2. Statischen musl veldeck-agent bauen:
cargo build --release --target x86_64-unknown-linux-musl -p veldeck-agent
```

## Architekturüberblick

~~~text
 Tauri-2-Desktop-App (Local / Remote)      Linux-Webserver (Single Binary / Docker)
 Windows / macOS / Linux                   Browser über HTTPS (direkt / Nginx / CF Tunnel)
             |                                               |
             +--------------- Gemeinsame Web-UI -------------+
                                    |
                             Rust-Core-Engine
                                    |
                              NodeTransport
                          /                   \
                 SSH via russh           Reverse-Tunnel-Listener
                       |                  ^  WSS :443 -> Noise XX/Ed25519 -> Yamux -> Protobuf
                       v                  |  ausgehend vom Agent initiiert
                   SSH-Host             veldeck-agent auf NAT-/Privat-Linux-Host
~~~

## Agent-Sicherheitsmodell

**`veldeck-agent` wird vollständig unabhängig von `veldeck-server` gebaut und paketiert** (kein SQLite, kein Axum, keine Web-UI-Abhängigkeiten).

| Eigenschaft | Implementiertes Verhalten |
| --- | --- |
| `2.21 MiB` Binary | Eigenständige statisch gelinkte Linux-`musl`-Binary (`opt-level="z"`, LTO, stripped). |
| `1.94 MiB` Idle-RAM | Single-Threaded Tokio, direktes `/proc`-Parsing (kein `sysinfo`), `nix`-PTY und On-Demand-Streams. |
| Keine Dauer-Schreibzugriffe | Metriken nur bei aktivem Abonnenten im Speicher erfasst. |
| Keine eingehenden Ports | Nur ausgehendes WSS auf TCP 443 mit `25s`-WS-Keepalives. |

### Lokal erzwungene Berechtigungsmodi

- **`observer`**: Nur-Lese-Telemetrie und Dienststatus (keine Shell, keine Schreibrechte).
- **`container`**: Richtlinienbegrenzte Container-Verwaltung (Compose auf lokal erlaubte Verzeichnisse beschränkt). Rohes `/var/run/docker.sock`-Forwarding ist **strikt verboten**; statische Policy-Prüfung blockiert `privileged: true`, `pid: host`, `network_mode: host` und sensible Host-Mounts.
- **`full`**: Vollständige Host-Administration inklusive PTY, Dateitransfer, nativer Konfigurationsbearbeitung und privilegiertem Runtime-Zugriff.

### Supply-Chain-Vertrauen & Zero Telemetry

- **Zero Telemetry**: Weder `veldeck-server` noch `veldeck-agent` senden Telemetriedaten.
- **Verifizierbare Releases**: [release.yml](../../.github/workflows/release.yml) veröffentlicht `SHA256SUMS` und GitHub Artifact Attestations (SLSA Provenance) für `v*`, `agent-v*` und `server-v*`. Siehe [SECURITY.md](../../SECURITY.md).

## Netzwerktopologie und NAT-Grenze

| Topologie | Verbindungsweg |
| --- | --- |
| **Öffentliche Control Plane + NAT-Nodes** | `veldeck-server` auf erreichbarem VPS betreiben; NAT-Agents verbinden sich über WSS :443. |
| **Privates LAN / Overlay-VPN (Tailscale, ZeroTier)** | Desktop-App oder lokalen Server im privaten Netz nutzen; Zugriff über private IPs per SSH oder Agent. |
| **Vollständig private Control Plane + entfernte NAT-Nodes** | Private Control Plane über **Cloudflare Tunnel** oder `frp` erreichbar machen. E2EE (Noise/Ed25519) verhindert Mitlesen durch Edge-Proxys. |

## Repository-Struktur

~~~text
veldeck/
├── Cargo.toml              # Rust-Workspace-Root (getrennte Server- & Agent-Builds)
├── crates/
│   ├── veldeck-proto/      # Protobuf-(.proto)-Schemas & geteilte Wire-Typen
│   ├── veldeck-wire/       # Noise XX + Ed25519-Bindung + Yamux + WS (ohne DB/Web)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, Vault, AI Copilot
│   ├── veldeck-server/     # Axum-Web-Control-Plane (bettet apps/web ein)
│   └── veldeck-agent/      # 2.21 MiB statischer musl-Linux-Agent (nur proto + wire)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Tauri-2-Shell (Local Mode bettet 127.0.0.1:0 Axum ein)
├── deploy/
│   ├── docker/             # Dockerfile.server & compose.server.yaml
│   └── systemd/            # veldeck-agent.service & atomarer A/B-Rollback-Switcher
└── docs/                   # RFCs und 9 lokalisierte READMEs
~~~

## Roadmap

| Phase | Umfang | Status |
| --- | --- | --- |
| 1 | Wire-Protokoll (`veldeck-proto` + `veldeck-wire`), unabhängiger `veldeck-agent` & `veldeck-server`, SSH/Agent-Transport, interaktives PTY, Dateitransfer, On-Demand-Metriken und echte Benchmarks. | **Implementiert** |
| 2 | Deklarative Docker-Compose- & Caddyfile-Workflows (Bearbeiten, Diff, Dry-Run-Validierung, atomares Schreiben mit Optimistic-Lock, Git-Verlauf/Rollback) plus Nur-Lese-Status. | **Implementiert** |
| 3 | Tauri-2-Desktop-App (Local & Remote), AI Ops Copilot, SQLite-WAL-Online-Backups, Docker/systemd-Deployment, SLSA-Release-Pipeline und A/B-Updates. | **Implementiert** |

## Lizenz

[Apache License 2.0](../../LICENSE)
