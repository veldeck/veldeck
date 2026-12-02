# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | [日本語](README.ja.md) | [Deutsch](README.de.md) | **Français** | [Português](README.pt.md) | [Русский](README.ru.md) | [한국어](README.ko.md) | [हिन्दी](README.hi.md)

Veldeck est un plan de contrôle et un agent à tunnel inversé ultraléger en Rust pour administrer des hôtes Linux sur le cloud, en homelab et dans des sous-réseaux privés. Exécutez la console comme serveur web Linux ou application desktop Tauri 2. Chaque hôte se connecte via SSH existant (sans installation) ou via un agent Linux statique indépendant de `<10 Mo`.

**Statut — Développement initial / Phase RFC.** Ce dépôt héberge la spécification d'architecture finalisée ([RFC-0001](../rfcs/RFC-0001-architecture.md)) et la feuille de route. Les chiffres de ressources sont des objectifs en attente de benchmarks à l'issue de la Phase 1.

## Pourquoi Veldeck ?

Sur un VPS de 512 Mo, un panneau résident de 200 Mo ou plus laisse peu de marge aux services métiers. Installer un panneau par serveur fragmente les accès, mises à jour et ports exposés, tandis qu'un NAS derrière CGNAT ne dispose même pas d'IP publique.

Veldeck centralise l'administration dans un plan de contrôle sans base de données externe :

- **Mode SSH sans installation** : aucun processus résident sur les hôtes joignables.
- **Mode agent ultraléger** : connexion sortante TCP 443 depuis les hôtes NAT/privés visant un **binaire statique musl d'environ ~5 Mo** et **5–10 Mo de RAM au repos**.
- **Les fichiers restent la source de vérité** : les piles Compose, proxys inverses et services systemd continuent de fonctionner même si Veldeck ou l'agent s'arrête.

## Fonctionnalités clés en conception

- **Serveur web Linux et console desktop Tauri 2.** Déployez `veldeck-server` en binaire unique Linux (intégrant l'interface web) ou en conteneur Docker, ou lancez l'application desktop Tauri 2 sur Windows, macOS ou Linux en **Mode Local** (moteur embarqué pour SSH direct et hôtes LAN/VPN) ou **Mode Client Distant** (connexion à un `veldeck-server` accessible).
- **Tunnel d'agent chiffré de bout en bout compatible proxy.** Les agents se connectent en HTTPS/WSS (`:443`) standard avec keepalives `<30s` pour traverser proprement Nginx, Caddy et Cloudflare Tunnel. Dans le WebSocket, un handshake mutuel **Noise XX (X25519)** lié aux clés d'identité **Ed25519** assure un chiffrement E2EE, avec **Yamux** pour le multiplexage et **Protobuf (`prost`)** pour la compatibilité ascendante/descendante des RPC.
- **Gestion déclarative centrée sur les fichiers.** Les fichiers natifs (`compose.yaml`, `Caddyfile` / Nginx, unités `systemd`) sont l'**unique source de vérité en écriture** : édition -> aperçu diff -> validation (`caddy validate` / `docker compose config`) -> écriture atomique avec verrou optimiste & commit Git -> rechargement. Les API d'exécution telles que Caddy Admin API sont strictement en **lecture seule**.
- **Vue unifiée, terminal web et gestionnaire de fichiers.** Consultez les métriques en direct, ouvrez des terminaux PTY interactifs (`xterm.js`) et transférez des fichiers sur hôtes SSH comme Agent depuis une interface unique.
- **AI Ops Copilot (Phase 3).** Exécuté exclusivement dans le plan de contrôle (jamais dans l'agent) : diagnostic en lecture seule, proposition de diff et validation opérateur dans la limite des permissions locales.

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

`NodeTransport` unifie PTY, fichiers, exécution de commandes et métriques. En cas d'asymétrie entre transports (SSH sans agent résident ou `sshd` bloquant les sockets Unix), le moteur bascule proprement en mode dégradé (ex. lecture `/proc` à la demande via SSH exec).

## Objectifs et modèle de sécurité de l'agent

Bien que développé dans un monorepo unique pour synchroniser le protocole et les versions, **`veldeck-agent` est compilé et distribué de manière totalement indépendante** de `veldeck-server` (zéro SQLite, zéro Axum, zéro dépendance UI).

| Objectif | Comportement attendu |
| --- | --- |
| Binaire ~5 Mo | Binaire statique Linux `musl` autonome (`opt-level="z"`, LTO, stripped). |
| 5–10 Mo RAM au repos | Threads async bornés, parsing direct `/proc` (sans `sysinfo`), PTY `nix` et flux à la demande. |
| Zéro écriture disque au repos | Métriques collectées en mémoire uniquement lorsqu'un abonné observe. |
| Zéro port entrant ouvert | WSS sortant sur TCP 443 uniquement avec keepalives WS de `25s`. |

### Modes de capacités imposés localement

Chaque hôte choisit localement un mode que le plan de contrôle distant ne peut jamais élever :

- **`observer`** : télémétrie et statut de services en lecture seule (pas de shell, pas d'écriture, pas de mutation).
- **`container`** : gestion de conteneurs filtrée par politique (Compose limité aux répertoires autorisés localement). Le transfert brut de `/var/run/docker.sock` n'est **jamais** autorisé dans ce mode car il équivaut à root ; `--privileged` et les montages sensibles de l'hôte sont bloqués sauf runtime rootless isolé.
- **`full`** : administration complète de l'hôte, incluant PTY interactif, transferts de fichiers, édition de configurations natives et accès privilégié aux runtimes (reconnu comme équivalent à root pour le démon Docker).

### Confiance logicielle et zéro télémétrie

- **Zéro télémétrie** : ni `veldeck-server` ni `veldeck-agent` n'envoient de statistiques ni de requêtes cachées.
- **Releases vérifiables** : les binaires officiels publieront `SHA256SUMS`, GitHub Artifact Attestations (SLSA provenance) et images GHCR. Voir [SECURITY.md](../../SECURITY.md).

## Topologie réseau et limites NAT

Veldeck résout le **NAT unilatéral** via des tunnels inversés WSS :443 et évite volontairement le P2P UDP hole punching et les relais publics.

| Topologie | Mode de connexion |
| --- | --- |
| **Plan de contrôle public + nœuds NAT** | Déployez `veldeck-server` sur un VPS accessible ; les agents NAT se connectent en sortant sur WSS :443. |
| **LAN privé / Overlay VPN (Tailscale, ZeroTier)** | Lancez l'app desktop ou le serveur local sur votre réseau privé ; connexion SSH ou agent via IP privées. |
| **Plan de contrôle totalement privé + nœuds NAT distants** | Exposez le plan de contrôle via **Cloudflare Tunnel** ou `frp`. Le chiffrement E2EE Noise/Ed25519 en couche applicative empêche les proxies de lire le trafic. |

## Structure du dépôt et pile technique

~~~text
veldeck/
├── Cargo.toml              # Racine workspace Rust (builds serveur & agent séparés)
├── crates/
│   ├── veldeck-proto/      # Schémas Protobuf (.proto) et types partagés
│   ├── veldeck-wire/       # Noise XX + lien Ed25519 + Yamux (sans DB/web)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, coffre chiffré
│   ├── veldeck-server/     # Plan de contrôle Axum (intègre apps/web)
│   └── veldeck-agent/      # Agent Linux musl ~5 Mo (uniquement proto + wire)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Enveloppe Tauri 2 (Mode Local intègre Axum 127.0.0.1:0)
└── docs/                   # RFCs et READMEs localisés
~~~

| Couche | Pile prévue |
| --- | --- |
| Protocole réseau | WSS `:443` + `snow` (`Noise_XX_25519_ChaChaPoly_BLAKE2s`) + `ed25519-dalek` + `yamux` + `prost` (Protobuf) |
| Plan de contrôle | Rust, Axum, `sqlx` (SQLite WAL embarqué), `russh` + `russh-sftp` + `russh-config`, Argon2id + XChaCha20-Poly1305 |
| Agent | Rust (`musl`), Tokio minimal, `rustls` (`ring`), PTY `nix`, parseur `/proc` direct |
| Desktop et UI | Tauri 2, React 19, TypeScript, Vite, Tailwind CSS v4, `@xterm/xterm`, CodeMirror 6 |

## Feuille de route

| Phase | Périmètre prévu |
| --- | --- |
| 1 | Protocole (`veldeck-proto` + `veldeck-wire`), `veldeck-agent` et `veldeck-server` indépendants, transports SSH et Agent, PTY interactif, transfert de fichiers, métriques à la demande et benchmarks réels. |
| 2 | Flux déclaratifs Docker Compose et Caddyfile (édition, diff, validation dry-run, écriture atomique avec verrou optimiste, historique/retour arrière Git) et inspection en lecture seule. |
| 3 | Application desktop Tauri 2 (Local & Remote), AI Ops Copilot, sauvegardes et mises à jour A/B pilotées par superviseur. |

## Licence

[Apache License 2.0](../../LICENSE)
