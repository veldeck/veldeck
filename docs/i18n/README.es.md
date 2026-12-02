# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | **Español** | [日本語](README.ja.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Português](README.pt.md) | [Русский](README.ru.md) | [한국어](README.ko.md) | [हिन्दी](README.hi.md)

Veldeck es un plano de control y agente de túnel inverso ultraligero en Rust para administrar servidores Linux en la nube, homelabs y subredes privadas. Ejecuta la consola como servidor web Linux o como app de escritorio Tauri 2. Cada host gestionado se conecta mediante SSH existente (sin instalación) o mediante un agente Linux estático independiente de `<10 MB`.

**Estado — Desarrollo temprano / Etapa RFC.** Este repositorio contiene la especificación de arquitectura finalizada ([RFC-0001](../rfcs/RFC-0001-architecture.md)) y la hoja de ruta. Las cifras de recursos son objetivos de diseño pendientes de benchmarks al entregar la Fase 1.

## ¿Por qué Veldeck?

En un VPS de 512 MB, un panel residente que consume 200 MB o más deja poco margen para las cargas de trabajo. Mantener un panel independiente por host fragmenta accesos, actualizaciones y puertos expuestos, mientras que un NAS doméstico detrás de CGNAT ni siquiera dispone de dirección pública.

Veldeck unifica la administración en un plano de control sin base de datos externa:

- **Modo SSH sin instalación**: no añade procesos residentes a hosts accesibles.
- **Modo agente ultraligero**: inicia una conexión saliente por TCP 443 desde hosts NAT/privados con el objetivo de un **binario musl estático de ~5 MB** y **5–10 MB de RAM en reposo**.
- **Los archivos son la fuente de verdad**: las pilas Compose, proxies inversos y servicios systemd siguen funcionando bajo sus propios supervisores aunque Veldeck o el agente se detengan.

## Características principales en diseño

- **Servidor web y consola de escritorio Tauri 2.** Despliega `veldeck-server` como binario Linux único (con la interfaz web integrada) o contenedor Docker, o ejecuta la app de escritorio Tauri 2 en Windows, macOS o Linux en **Modo Local** (motor embebido para SSH directo y hosts LAN/VPN) o **Modo Cliente Remoto** (conexión a un `veldeck-server` accesible).
- **Túnel de agente cifrado de extremo a extremo compatible con proxies.** Los agentes se conectan por HTTPS/WSS (`:443`) estándar con keepalives `<30s` para atravesar Nginx, Caddy y Cloudflare Tunnel sin problemas. Dentro del WebSocket, un handshake mutuo **Noise XX (X25519)** vinculado a claves de identidad **Ed25519** a largo plazo ofrece cifrado E2EE, con **Yamux** multiplexando flujos y **Protobuf (`prost`)** garantizando compatibilidad entre versiones.
- **Gestión declarativa centrada en archivos.** Los archivos nativos (`compose.yaml`, `Caddyfile` / Nginx, unidades `systemd`) son la **única fuente de verdad de escritura**: editar -> vista previa diff -> validar (`caddy validate` / `docker compose config`) -> escritura atómica con bloqueo optimista y commit Git -> recargar. Interfaces como Caddy Admin API son estrictamente de **solo lectura**.
- **Vista unificada, terminal web y gestor de archivos.** Inspecciona métricas en vivo, abre terminales PTY interactivos (`xterm.js`) y transfiere archivos en hosts SSH y Agent desde una sola interfaz.
- **AI Ops Copilot (Fase 3).** Se ejecuta únicamente en el plano de control (nunca en el agente): realiza diagnósticos de solo lectura, muestra los cambios propuestos con su diff y espera aprobación dentro de los permisos locales del nodo.

## Visión general de la arquitectura

~~~text
 App de escritorio Tauri 2 (Local/Remote)  Servidor web Linux (binario único / Docker)
 Windows / macOS / Linux                   Navegador HTTPS (directo / Nginx / CF Tunnel)
             |                                               |
             +------------ Interfaz web compartida ----------+
                                    |
                           Motor central en Rust
                                    |
                              NodeTransport
                          /                   \
                 SSH vía russh           Listener de túnel inverso
                       |                  ^  WSS :443 -> Noise XX/Ed25519 -> Yamux -> Protobuf
                       v                  |  iniciado hacia fuera por el agente
                   Host SSH             veldeck-agent en host Linux NAT / privado
~~~

`NodeTransport` ofrece una interfaz unificada para sesiones PTY, archivos, comandos y métricas. Cuando los transportes difieren (como SSH sin agente residente o `sshd` sin reenvío de Unix sockets), el motor degrada con elegancia (p. ej., lectura bajo demanda de `/proc` sobre SSH exec).

## Objetivos y modelo de seguridad del agente

Aunque se desarrolla en un único monorepo para cambios atómicos de protocolo y versiones alineadas, **`veldeck-agent` se compila y empaqueta de forma completamente independiente** de `veldeck-server` (cero SQLite, cero Axum, cero dependencias de UI).

| Objetivo | Comportamiento esperado |
| --- | --- |
| Binario de ~5 MB | Binario Linux `musl` estático independiente (`opt-level="z"`, LTO, stripped). |
| 5–10 MB RAM en reposo | Hilos asíncronos acotados, métricas directas de `/proc` (sin `sysinfo`), PTY con `nix` y flujos bajo demanda. |
| Cero escrituras en disco en reposo | Métricas muestreadas en memoria solo con suscriptores activos. |
| Cero puertos entrantes | Solo WSS saliente en TCP 443 con keepalives WS de `25s`. |

### Modos de capacidad aplicados localmente

Cada host selecciona localmente un modo que el plano de control remoto nunca puede escalar:

- **`observer`**: telemetría y estado de solo lectura (sin shell, sin escritura de archivos, sin cambios).
- **`container`**: gestión de contenedores filtrada por políticas (Compose limitado a directorios permitidos localmente). El reenvío bruto de `/var/run/docker.sock` **nunca** está permitido en este modo porque equivale a root; `--privileged` y montajes sensibles del host quedan bloqueados salvo runtime rootless aislado.
- **`full`**: administración completa del host, incluyendo PTY interactivo, archivos, edición de configuraciones nativas y acceso privilegiado a runtimes (equivalente a root para el demonio Docker).

### Confianza en la cadena de suministro y cero telemetría

- **Cero telemetría**: ni `veldeck-server` ni `veldeck-agent` envían analíticas ni tráfico oculto.
- **Compilaciones verificables**: las versiones oficiales publicarán `SHA256SUMS` y GitHub Artifact Attestations (SLSA provenance) junto con imágenes en GHCR. Ver [SECURITY.md](../../SECURITY.md).

## Topología de red y límites de NAT

Veldeck resuelve el **NAT unilateral** mediante túneles inversos WSS :443 y evita deliberadamente P2P UDP hole punching o relays públicos.

| Topología | Cómo se conecta |
| --- | --- |
| **Plano de control público + nodos NAT** | Despliega `veldeck-server` en cualquier VPS accesible; los agentes NAT conectan por WSS :443. |
| **LAN privada / Overlay VPN (Tailscale, ZeroTier)** | Ejecuta la app de escritorio o servidor local en tu red privada; conecta por SSH o agente sobre IPs privadas. |
| **Plano de control totalmente privado + nodos NAT remotos** | Expón el plano de control vía **Cloudflare Tunnel** o `frp`. El cifrado E2EE Noise/Ed25519 en capa de aplicación impide que los proxies lean el tráfico. |

## Estructura del repositorio y stack

~~~text
veldeck/
├── Cargo.toml              # Raíz del workspace Rust (compilación independiente)
├── crates/
│   ├── veldeck-proto/      # Esquemas Protobuf (.proto) y tipos compartidos
│   ├── veldeck-wire/       # Noise XX + vínculo Ed25519 + Yamux (sin DB/web)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, bóveda cifrada
│   ├── veldeck-server/     # Plano de control Axum (embebe apps/web)
│   └── veldeck-agent/      # Agente Linux musl ~5 MB (solo proto + wire)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Contenedor Tauri 2 (Modo Local embebe Axum 127.0.0.1:0)
└── docs/                   # RFCs y READMEs localizados
~~~

| Capa | Stack planificado |
| --- | --- |
| Protocolo de red | WSS `:443` + `snow` (`Noise_XX_25519_ChaChaPoly_BLAKE2s`) + `ed25519-dalek` + `yamux` + `prost` (Protobuf) |
| Plano de control | Rust, Axum, `sqlx` (SQLite embebido WAL), `russh` + `russh-sftp` + `russh-config`, Argon2id + XChaCha20-Poly1305 |
| Agente | Rust (`musl`), Tokio mínimo, `rustls` (`ring`), PTY con `nix`, parser directo de `/proc` |
| Escritorio y UI | Tauri 2, React 19, TypeScript, Vite, Tailwind CSS v4, `@xterm/xterm`, CodeMirror 6 |

## Hoja de ruta

| Fase | Alcance planificado |
| --- | --- |
| 1 | Protocolo de red (`veldeck-proto` + `veldeck-wire`), `veldeck-agent` y `veldeck-server` independientes, transportes SSH y Agent, PTY interactivo, transferencia de archivos, métricas bajo demanda y benchmarks reales. |
| 2 | Flujos declarativos de Docker Compose y Caddyfile (edición, diff, validación dry-run, escritura atómica con bloqueo optimista, Git/rollback) e inspección de solo lectura. |
| 3 | App de escritorio Tauri 2 (modos Local y Remote), AI Ops Copilot, copias de seguridad y actualizaciones A/B respaldadas por supervisor. |

## Licencia

[Apache License 2.0](../../LICENSE)
