# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | [日本語](README.ja.md) | [Deutsch](README.de.md) | **Français** | [Português](README.pt.md) | [Русский](README.ru.md) | [한국어](README.ko.md) | [हिन्दी](README.hi.md)

Veldeck est un plan de contrôle et un agent à tunnel inversé ultraléger en Rust pour administrer des hôtes Linux sur le cloud, en homelab et dans des sous-réseaux privés. Exécutez la console comme serveur web Linux ou application desktop Tauri 2. Chaque hôte se connecte via SSH existant (sans installation) ou via un agent Linux statique indépendant de `<10 Mo`.

**Statut — Phases 1, 2 et 3 implémentées (`v0.1.0`).** L'architecture complète de [RFC-0001](../rfcs/RFC-0001-architecture.md) est implémentée et vérifiée de bout en bout : protocole de tunnel inversé chiffré, `veldeck-agent` statique musl autonome, `veldeck-server` unifié (SQLite WAL + SSH + Agent Hub + interface React 19 embarquée), flux déclaratifs Docker Compose et Caddyfile avec retour arrière Git, AI Ops Copilot côté plan de contrôle, sauvegardes SQLite WAL à chaud, mises à jour A/B supervisées et application desktop Tauri 2.

### Benchmarks mesurés de `veldeck-agent` (`x86_64-unknown-linux-musl`, Phases 1–3)

| Métrique | Cible | Mesuré (`v0.1.0`) |
| --- | --- | --- |
| Taille du binaire musl statique | ~5 Mo | **`2.21 MiB`** (`2,315,240 bytes`, `static-pie linked, stripped`) |
| Mémoire au repos connecté (`VmRSS`) | 5–10 Mo | **`1.94 MiB`** (`1,984 kB`, `RssAnon: 380 kB`, `Threads: 1`) |

## Pourquoi Veldeck ?

Sur un VPS de 512 Mo, un panneau résident de 200 Mo ou plus laisse peu de marge aux services métiers. Installer un panneau par serveur fragmente les accès, mises à jour et ports exposés, tandis qu'un NAS derrière CGNAT ne dispose même pas d'IP publique.

Veldeck centralise l'administration dans un plan de contrôle sans base de données externe :

- **Mode SSH sans installation** : aucun processus résident sur les hôtes joignables.
- **Mode agent ultraléger** : connexion sortante TCP 443 depuis les hôtes NAT/privés dans un **binaire statique musl de `2.21 MiB`** avec **`1.94 MiB` de RAM au repos connecté**.
- **Les fichiers restent la source de vérité** : les piles Compose, proxys inverses et services systemd continuent de fonctionner même si Veldeck ou l'agent s'arrête.

## Fonctionnalités implémentées

- **Serveur web Linux et console desktop Tauri 2.** Déployez `veldeck-server` en binaire unique Linux (intégrant l'interface React 19) ou en conteneur Docker (`deploy/docker/`), ou lancez l'application Tauri 2 (`apps/desktop/`) en **Mode Local** (moteur embarqué `127.0.0.1:0` protégé par jeton Bearer 256 bits) ou **Mode Client Distant**.
- **Tunnel d'agent chiffré de bout en bout compatible proxy.** Les agents se connectent en HTTPS/WSS (`:443`) standard avec keepalives `25s` pour traverser proprement Nginx, Caddy et Cloudflare Tunnel. Dans le WebSocket, un handshake mutuel **Noise XX (X25519)** lié aux clés **Ed25519** assure un chiffrement E2EE, avec **Yamux** et **Protobuf (`prost`)**.
- **Gestion déclarative centrée sur les fichiers.** Les fichiers natifs (`compose.yaml`, `Caddyfile`) sont l'**unique source de vérité en écriture** : édition -> diff en direct -> validation (`docker compose config` / `caddy validate`) -> écriture atomique avec verrou optimiste & commit Git -> rechargement, plus rollback Git en un clic. L'API Admin Caddy (`127.0.0.1:2019`) est strictement en **GET lecture seule**.
- **Vue unifiée, terminal web et gestionnaire de fichiers.** Métriques `/proc` en direct, terminaux PTY interactifs (`xterm.js`) et fichiers avec verrou optimiste SHA-256 pour SSH et Agent.
- **AI Ops Copilot, sauvegardes en ligne et mises à jour A/B.** Copilot s'exécute exclusivement dans `veldeck-core` (jamais dans l'agent) : diagnostic en lecture seule -> diff -> validation opérateur. Inclut les instantanés SQLite WAL (`VACUUM INTO`) et la mise à jour A/B vérifiée par SHA-256 (`veldeck-agent stage-update` + [veldeck-agent-ab-switch.sh](../../deploy/systemd/veldeck-agent-ab-switch.sh)).

## Démarrage rapide

```bash
# 1. Construire l'UI et lancer veldeck-server
cd apps/web && npm ci && npm run build && cd ../..
VELDECK_BIND="0.0.0.0:8080" VELDECK_DATA_DIR="./data" VELDECK_PUBLIC_URL="http://localhost:8080" \
  cargo run --release -p veldeck-server

# Ou déployer via Docker Compose :
docker compose -f deploy/docker/compose.server.yaml up -d --build

# 2. Compiler veldeck-agent (musl statique) :
cargo build --release --target x86_64-unknown-linux-musl -p veldeck-agent
```

## Vue d'ensemble de l'architecture

~~~text
 App desktop Tauri 2 (Local / Remote)      Serveur web Linux (binaire unique / Docker)
 Windows / macOS / Linux                   Navigateur HTTPS (direct / Nginx / CF Tunnel)
             |                                               |
             +------------ Interface web partagée -----------+
                                    |
                             Moteur cœur Rust
                                    |
                              NodeTransport
                          /                   \
                 SSH via russh           Écoute tunnel inversé
                       |                  ^  WSS :443 -> Noise XX/Ed25519 -> Yamux -> Protobuf
                       v                  |  initié en sortant par l'agent
                   Hôte SSH             veldeck-agent sur hôte Linux NAT / privé
~~~

## Modèle de sécurité de l'agent

**`veldeck-agent` est compilé et distribué de manière totalement indépendante** de `veldeck-server` (zéro SQLite, zéro Axum, zéro dépendance UI).

| Propriété | Comportement implémenté |
| --- | --- |
| Binaire `2.21 MiB` | Binaire statique Linux `musl` autonome (`opt-level="z"`, LTO, stripped). |
| `1.94 MiB` RAM au repos | Runtime Tokio mono-thread, parsing direct `/proc` (sans `sysinfo`), PTY `nix` et flux à la demande. |
| Zéro écriture disque au repos | Métriques collectées en mémoire uniquement lorsqu'un abonné observe. |
| Zéro port entrant ouvert | WSS sortant sur TCP 443 uniquement avec keepalives WS de `25s`. |

### Modes de capacités imposés localement

- **`observer`** : télémétrie et statut de services en lecture seule (pas de shell, pas d'écriture, pas de mutation).
- **`container`** : gestion de conteneurs filtrée par politique (Compose limité aux répertoires autorisés localement). Le transfert brut de `/var/run/docker.sock` n'est **jamais** autorisé ; la validation statique bloque `privileged: true`, `pid: host`, `network_mode: host` et les montages sensibles de l'hôte.
- **`full`** : administration complète de l'hôte, incluant PTY interactif, transferts de fichiers, édition de configurations natives et accès privilégié aux runtimes.

### Confiance logicielle et zéro télémétrie

- **Zéro télémétrie** : ni `veldeck-server` ni `veldeck-agent` n'envoient de statistiques.
- **Releases vérifiables** : [release.yml](../../.github/workflows/release.yml) publie `SHA256SUMS` et GitHub Artifact Attestations (SLSA provenance) pour `v*`, `agent-v*` et `server-v*`. Voir [SECURITY.md](../../SECURITY.md).

## Topologie réseau et limites NAT

| Topologie | Mode de connexion |
| --- | --- |
| **Plan de contrôle public + nœuds NAT** | Déployez `veldeck-server` sur un VPS accessible ; les agents NAT se connectent en sortant sur WSS :443. |
| **LAN privé / Overlay VPN (Tailscale, ZeroTier)** | Lancez l'app desktop ou le serveur local sur votre réseau privé ; connexion SSH ou agent via IP privées. |
| **Plan de contrôle totalement privé + nœuds NAT distants** | Exposez le plan de contrôle via **Cloudflare Tunnel** ou `frp`. Le chiffrement E2EE Noise/Ed25519 empêche les proxies de lire le trafic. |

## Structure du dépôt

~~~text
veldeck/
├── Cargo.toml              # Racine workspace Rust (builds serveur & agent séparés)
├── crates/
│   ├── veldeck-proto/      # Schémas Protobuf (.proto) et types partagés
│   ├── veldeck-wire/       # Noise XX + lien Ed25519 + Yamux + WS (sans DB/web)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, coffre chiffré, AI Copilot
│   ├── veldeck-server/     # Plan de contrôle Axum (intègre apps/web)
│   └── veldeck-agent/      # Agent Linux musl de 2.21 MiB (uniquement proto + wire)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Enveloppe Tauri 2 (Mode Local intègre Axum 127.0.0.1:0)
├── deploy/
│   ├── docker/             # Dockerfile.server et compose.server.yaml
│   └── systemd/            # veldeck-agent.service et bascule A/B atomique
└── docs/                   # RFCs et 9 READMEs localisés
~~~

## Feuille de route

| Phase | Périmètre | Statut |
| --- | --- | --- |
| 1 | Protocole (`veldeck-proto` + `veldeck-wire`), `veldeck-agent` et `veldeck-server` indépendants, transports SSH et Agent, PTY interactif, transfert de fichiers, métriques à la demande et benchmarks réels. | **Implémenté** |
| 2 | Flux déclaratifs Docker Compose et Caddyfile (édition, diff, validation dry-run, écriture atomique avec verrou optimiste, historique/retour arrière Git) et inspection en lecture seule. | **Implémenté** |
| 3 | Application desktop Tauri 2 (Local & Remote), AI Ops Copilot, sauvegardes SQLite WAL en ligne, déploiement Docker/systemd, pipeline SLSA et mises à jour A/B. | **Implémenté** |

## Licence

[Apache License 2.0](../../LICENSE)
