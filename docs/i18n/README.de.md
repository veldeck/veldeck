# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | [日本語](README.ja.md) | **Deutsch** | [Français](README.fr.md) | [Português](README.pt.md) | [Русский](README.ru.md) | [한국어](README.ko.md) | [हिन्दी](README.hi.md)

Veldeck ist eine ultraleichte Rust Control Plane samt Reverse-Tunnel-Agent zur Verwaltung von Linux-Hosts in Cloud-Netzwerken, Homelabs und privaten Subnetzen. Betreibe die Konsole als Linux-Webserver oder als Tauri-2-Desktop-App. Jeder verwaltete Host verbindet sich entweder über bestehendes SSH (Zero-Install) oder über einen eigenständigen statischen Linux-Agent unter `<10 MB`.

**Status — Frühe Entwicklung / RFC-Phase.** Dieses Repository enthält die finalisierte Architekturspezifikation ([RFC-0001](../rfcs/RFC-0001-architecture.md)) und Roadmap. Ressourcenwerte sind Entwicklungsziele, die mit Phase 1 gebenchmarkt werden.

## Warum Veldeck?

Auf einem 512-MB-VPS lässt ein dauerhaft laufendes Panel mit 200 MB+ RAM kaum Raum für Workloads. Ein separates Panel pro Server zersplittert Logins, Updates und offene Ports, und ein Heim-NAS hinter CGNAT hat oft nicht einmal eine öffentliche IP.

Veldeck bündelt alles in einer Control Plane ohne externe Datenbank:

- **Zero-Install-SSH-Modus**: kein residenter Prozess auf erreichbaren Hosts.
- **Ultraleichter Agent-Modus**: ausgehende TCP-443-Verbindung von NAT-/Privat-Hosts mit dem Ziel einer **~5 MB großen statischen musl-Binary** und **5–10 MB Idle-RAM**.
- **Dateien bleiben Source of Truth**: Compose-Stacks, Reverse-Proxys und systemd-Dienste laufen unter ihren eigenen Supervisoren weiter, auch wenn Veldeck oder der Agent stoppt.

## Geplante Kernfunktionen

- **Linux-Webserver & Tauri-2-Desktop-Konsole.** Betreibe `veldeck-server` als einzelne Linux-Binary (inkl. eingebetteter Web-UI) oder Docker-Container oder nutze die Tauri-2-Desktop-App unter Windows, macOS und Linux im **Local Mode** (eingebettete Engine für direktes SSH und LAN/VPN-Hosts) oder **Remote Client Mode** (Verbindung zu einem erreichbaren `veldeck-server`).
- **Proxy-kompatibler Ende-zu-Ende-verschlüsselter Agent-Tunnel.** Agents verbinden sich ausgehend über Standard-HTTPS/WSS (`:443`) mit `<30s`-WebSocket-Keepalives und durchqueren Nginx, Caddy und Cloudflare Tunnel problemlos. Innerhalb des WebSockets sorgt ein gegenseitiger **Noise-XX-(X25519)-Handshake**, gebunden an langfristige **Ed25519**-Identitätsschlüssel, für E2EE; **Yamux** multiplext logische Streams und **Protobuf (`prost`)** sichert versionskompatible RPC-Weiterentwicklung.
- **Deklaratives, dateibasiertes Dienstmanagement.** Native Dateien (`compose.yaml`, `Caddyfile` / Nginx-Konfigs, `systemd`-Units) sind die **alleinige schreibende Source of Truth**: Bearbeiten -> Diff-Vorschau -> Validierung (`caddy validate` / `docker compose config`) -> atomares Schreiben mit Optimistic-Lock & Git-Commit -> Reload. Laufzeit-APIs wie die Caddy Admin API sind strikt **schreibgeschützt**.
- **Einheitliche Flottenübersicht, Web-Terminal & Dateimanager.** Prüfe Live-Metriken, öffne interaktive PTY-Terminals (`xterm.js`) und übertrage Dateien über SSH- und Agent-Hosts hinweg in einer UI.
- **AI Ops Copilot (Phase 3).** Läuft ausschließlich in der Control Plane (nie im Agent): startet mit schreibgeschützter Diagnose, zeigt Änderungen mit Diff und wartet auf Freigabe im Rahmen der lokalen Node-Berechtigungen.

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

`NodeTransport` vereinheitlicht PTY, Dateien, Befehlsausführung und Metriken. Wo sich Transporte unterscheiden (z. B. agentenloses SSH oder gesperrtes Unix-Socket-Forwarding im `sshd`), erfolgt ein sauberer Fallback (z. B. On-Demand-`/proc`-Abfrage per SSH exec).

## Agent-Ziele und Sicherheitsmodell

Obwohl die Entwicklung für atomare Protokolländerungen und synchrone Releases in einem Monorepo stattfindet, wird **`veldeck-agent` vollständig unabhängig von `veldeck-server` gebaut und paketiert** (kein SQLite, kein Axum, keine Web-UI-Abhängigkeiten).

| Ziel | Erwartetes Verhalten |
| --- | --- |
| ~5 MB Binary | Eigenständige statisch gelinkte Linux-`musl`-Binary (`opt-level="z"`, LTO, stripped). |
| 5–10 MB Idle-RAM | Begrenzte Async-Worker-Threads, direktes `/proc`-Parsing (kein `sysinfo`), `nix`-PTY und On-Demand-Streams. |
| Keine Dauer-Schreibzugriffe | Metriken nur bei aktivem Abonnenten im Speicher erfasst. |
| Keine eingehenden Ports | Nur ausgehendes WSS auf TCP 443 mit `25s`-WS-Keepalives. |

### Lokal erzwungene Berechtigungsmodi

Jeder Agent-Host wählt lokal einen Modus, den die Control Plane niemals eskalieren kann:

- **`observer`**: Nur-Lese-Telemetrie und Dienststatus (keine Shell, keine Dateischreibrechte, keine Änderungen).
- **`container`**: Richtlinienbegrenzte Container-Verwaltung (Compose-Aktionen auf lokal erlaubte Verzeichnisse beschränkt). Rohes `/var/run/docker.sock`-Forwarding ist in diesem Modus **strikt verboten**, da es root-äquivalent ist; `--privileged` und sensible Host-Mounts werden blockiert, sofern keine isolierte Rootless-Runtime genutzt wird.
- **`full`**: Vollständige Host-Administration inklusive interaktivem PTY, Dateitransfer, nativer Konfigurationsbearbeitung und privilegiertem Runtime-Zugriff (ausdrücklich als root-äquivalent für den Host-Docker-Daemon ausgewiesen).

### Supply-Chain-Vertrauen & Zero Telemetry

- **Zero Telemetry**: Weder `veldeck-server` noch `veldeck-agent` senden Telemetrie- oder Nutzungsdaten.
- **Verifizierbare Releases**: Offizielle Builds liefern `SHA256SUMS`, GitHub Artifact Attestations (SLSA Provenance) und GHCR-Images. Siehe [SECURITY.md](../../SECURITY.md).

## Netzwerktopologie und NAT-Grenze

Veldeck löst **einseitiges NAT** per ausgehendem WSS-:443-Tunnel und verzichtet bewusst auf P2P-UDP-Hole-Punching sowie öffentliche Relays.

| Topologie | Verbindungsweg |
| --- | --- |
| **Öffentliche Control Plane + NAT-Nodes** | `veldeck-server` auf erreichbarem VPS betreiben; NAT-Agents verbinden sich über WSS :443. |
| **Privates LAN / Overlay-VPN (Tailscale, ZeroTier)** | Desktop-App oder lokalen Server im privaten Netz nutzen; Zugriff über private IPs per SSH oder Agent. |
| **Vollständig private Control Plane + entfernte NAT-Nodes** | Private Control Plane über **Cloudflare Tunnel** oder `frp` erreichbar machen. Anwendungsschicht-E2EE (Noise/Ed25519) verhindert Mitlesen durch Edge-Proxys. |

## Repository-Struktur & Tech-Stack

~~~text
veldeck/
├── Cargo.toml              # Rust-Workspace-Root (getrennte Server- & Agent-Builds)
├── crates/
│   ├── veldeck-proto/      # Protobuf-(.proto)-Schemas & geteilte Wire-Typen
│   ├── veldeck-wire/       # Noise XX + Ed25519-Bindung + Yamux (ohne DB/Web)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, verschlüsselte Secrets
│   ├── veldeck-server/     # Axum-Web-Control-Plane (bettet apps/web ein)
│   └── veldeck-agent/      # ~5 MB statischer musl-Linux-Agent (nur proto + wire)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Tauri-2-Shell (Local Mode bettet 127.0.0.1:0 Axum ein)
└── docs/                   # RFCs und lokalisierte READMEs
~~~

| Schicht | Geplanter Stack |
| --- | --- |
| Wire-Protokoll | Standard-WSS `:443` + `snow` (`Noise_XX_25519_ChaChaPoly_BLAKE2s`) + `ed25519-dalek` + `yamux` + `prost` (Protobuf) |
| Control Plane | Rust, Axum, `sqlx` (bundled SQLite WAL), `russh` + `russh-sftp` + `russh-config`, Argon2id + XChaCha20-Poly1305 |
| Agent | Rust (`musl`), minimales Tokio, `rustls` (`ring`), `nix`-PTY, direkter `/proc`-Parser |
| Desktop & UI | Tauri 2, React 19, TypeScript, Vite, Tailwind CSS v4, `@xterm/xterm`, CodeMirror 6 |

## Roadmap

| Phase | Geplanter Umfang |
| --- | --- |
| 1 | Wire-Protokoll (`veldeck-proto` + `veldeck-wire`), unabhängiger `veldeck-agent` & `veldeck-server`, SSH/Agent-Transport, interaktives PTY, Dateitransfer, On-Demand-Metriken und echte Benchmarks. |
| 2 | Deklarative Docker-Compose- & Caddyfile-Workflows (Bearbeiten, Diff, Dry-Run-Validierung, atomares Schreiben mit Optimistic-Lock, Git-Verlauf/Rollback) plus Nur-Lese-Status. |
| 3 | Tauri-2-Desktop-App (Local & Remote), AI Ops Copilot, Backup-Workflows und Supervisor-gestützte A/B-Updates. |

## Lizenz

[Apache License 2.0](../../LICENSE)
