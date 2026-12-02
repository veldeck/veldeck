# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | **Español** | [日本語](README.ja.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Português](README.pt.md) | [Русский](README.ru.md) | [한국어](README.ko.md) | [हिन्दी](README.hi.md)

Veldeck es un plano de control y agente de túnel inverso ultraligero en Rust para administrar servidores Linux en la nube, homelabs y subredes privadas. Ejecuta la consola como servidor web Linux o como app de escritorio Tauri 2. Cada host gestionado se conecta mediante SSH existente (sin instalación) o mediante un agente Linux estático independiente de `<10 MB`.

**Estado — Fases 1, 2 y 3 implementadas (`v0.1.0`).** La arquitectura completa definida en [RFC-0001](../rfcs/RFC-0001-architecture.md) está implementada y verificada de extremo a extremo: protocolo de túnel inverso cifrado, `veldeck-agent` musl estático independiente, `veldeck-server` unificado (SQLite WAL + SSH + Agent Hub + interfaz React 19 embebida), flujos declarativos de Docker Compose y Caddyfile con rollback en Git, AI Ops Copilot en el plano de control, copias en caliente SQLite WAL, actualizaciones A/B con supervisor y app de escritorio Tauri 2.

### Benchmarks medidos de `veldeck-agent` (`x86_64-unknown-linux-musl`, Fases 1–3)

| Métrica | Objetivo | Medido (`v0.1.0`) |
| --- | --- | --- |
| Tamaño binario musl estático | ~5 MB | **`2.21 MiB`** (`2,315,240 bytes`, `static-pie linked, stripped`) |
| Memoria en reposo conectado (`VmRSS`) | 5–10 MB | **`1.94 MiB`** (`1,984 kB`, `RssAnon: 380 kB`, `Threads: 1`) |

## ¿Por qué Veldeck?

En un VPS de 512 MB, un panel residente que consume 200 MB o más deja poco margen para las cargas de trabajo. Mantener un panel independiente por host fragmenta accesos, actualizaciones y puertos expuestos, mientras que un NAS doméstico detrás de CGNAT ni siquiera dispone de dirección pública.

Veldeck unifica la administración en un plano de control sin base de datos externa:

- **Modo SSH sin instalación**: no añade procesos residentes a hosts accesibles.
- **Modo agente ultraligero**: inicia una conexión saliente por TCP 443 desde hosts NAT/privados en un **binario musl estático de `2.21 MiB`** con **`1.94 MiB` de RAM en reposo conectado**.
- **Los archivos son la fuente de verdad**: las pilas Compose, proxies inversos y servicios systemd siguen funcionando bajo sus propios supervisores aunque Veldeck o el agente se detengan.

## Características implementadas

- **Servidor web y consola de escritorio Tauri 2.** Despliega `veldeck-server` como binario Linux único (con interfaz React 19 integrada) o contenedor Docker (`deploy/docker/`), o ejecuta la app Tauri 2 (`apps/desktop/`) en **Modo Local** (motor embebido `127.0.0.1:0` con token Bearer de 256 bits por inicio) o **Modo Cliente Remoto**.
- **Túnel de agente cifrado de extremo a extremo compatible con proxies.** Los agentes se conectan por HTTPS/WSS (`:443`) estándar con keepalives de `25s` para atravesar Nginx, Caddy y Cloudflare Tunnel sin problemas. Dentro del WebSocket, un handshake mutuo **Noise XX (X25519)** vinculado a claves de identidad **Ed25519** ofrece cifrado E2EE, con **Yamux** multiplexando flujos y **Protobuf (`prost`)** garantizando compatibilidad entre versiones.
- **Gestión declarativa centrada en archivos.** Los archivos nativos (`compose.yaml`, `Caddyfile`) son la **única fuente de verdad de escritura**: editar -> diff en vivo -> validar (`docker compose config` / `caddy validate`) -> escritura atómica con bloqueo optimista y commit Git -> recargar/aplicar, con rollback en Git en un clic. La API de administración de Caddy (`127.0.0.1:2019`) es estrictamente **GET de solo lectura**.
- **Vista unificada, terminal web y gestor de archivos.** Inspecciona métricas `/proc` en vivo, abre terminales PTY interactivos (`xterm.js`) y edita/transfiere archivos con bloqueo optimista SHA-256 en hosts SSH y Agent.
- **AI Ops Copilot en plano de control, copias en línea y actualizaciones A/B.** Copilot se ejecuta solo en `veldeck-core` (nunca en el agente): diagnóstico de solo lectura -> propuesta diff -> aprobación humana. Incluye instantáneas SQLite WAL (`VACUUM INTO`) y staging A/B verificado con SHA-256 (`veldeck-agent stage-update` + [veldeck-agent-ab-switch.sh](../../deploy/systemd/veldeck-agent-ab-switch.sh)).

## Inicio rápido

```bash
# 1. Compilar la UI y arrancar veldeck-server
cd apps/web && npm ci && npm run build && cd ../..
VELDECK_BIND="0.0.0.0:8080" VELDECK_DATA_DIR="./data" VELDECK_PUBLIC_URL="http://localhost:8080" \
  cargo run --release -p veldeck-server

# O desplegar con Docker Compose:
docker compose -f deploy/docker/compose.server.yaml up -d --build

# 2. Compilar y conectar veldeck-agent (musl estático):
cargo build --release --target x86_64-unknown-linux-musl -p veldeck-agent
```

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

`NodeTransport` ofrece una interfaz unificada para sesiones PTY, archivos, comandos, flujos Compose/Caddy y métricas.

## Modelo de seguridad del agente

**`veldeck-agent` se compila y empaqueta de forma completamente independiente** de `veldeck-server` (cero SQLite, cero Axum, cero dependencias de UI).

| Propiedad | Comportamiento implementado |
| --- | --- |
| Binario de `2.21 MiB` | Binario Linux `musl` estático independiente (`opt-level="z"`, LTO, stripped). |
| `1.94 MiB` RAM en reposo | Runtime Tokio de un solo hilo, métricas directas de `/proc` (sin `sysinfo`), PTY con `nix` y flujos bajo demanda. |
| Cero escrituras en disco en reposo | Métricas muestreadas en memoria solo con suscriptores activos. |
| Cero puertos entrantes | Solo WSS saliente en TCP 443 con keepalives WS de `25s`. |

### Modos de capacidad aplicados localmente

- **`observer`**: telemetría y estado de solo lectura (sin shell, sin escritura de archivos, sin cambios).
- **`container`**: gestión de contenedores filtrada por políticas (Compose limitado a directorios permitidos localmente). El reenvío bruto de `/var/run/docker.sock` **nunca** está permitido; la validación estática bloquea `privileged: true`, `pid: host`, `network_mode: host` y montajes sensibles del host.
- **`full`**: administración completa del host, incluyendo PTY interactivo, archivos, edición de configuraciones nativas y acceso privilegiado a runtimes.

### Confianza en la cadena de suministro y cero telemetría

- **Cero telemetría**: ni `veldeck-server` ni `veldeck-agent` envían analíticas ni tráfico oculto.
- **Compilaciones verificables**: [release.yml](../../.github/workflows/release.yml) publica `SHA256SUMS` y GitHub Artifact Attestations (SLSA provenance) para tags `v*`, `agent-v*` y `server-v*`. Ver [SECURITY.md](../../SECURITY.md).

## Topología de red y límites de NAT

| Topología | Cómo se conecta |
| --- | --- |
| **Plano de control público + nodos NAT** | Despliega `veldeck-server` en cualquier VPS accesible; los agentes NAT conectan por WSS :443. |
| **LAN privada / Overlay VPN (Tailscale, ZeroTier)** | Ejecuta la app de escritorio o servidor local en tu red privada; conecta por SSH o agente sobre IPs privadas. |
| **Plano de control totalmente privado + nodos NAT remotos** | Expón el plano de control vía **Cloudflare Tunnel** o `frp`. El cifrado E2EE Noise/Ed25519 impide que los proxies lean el tráfico. |

## Estructura del repositorio y stack

~~~text
veldeck/
├── Cargo.toml              # Raíz del workspace Rust (compilación independiente)
├── crates/
│   ├── veldeck-proto/      # Esquemas Protobuf (.proto) y tipos compartidos
│   ├── veldeck-wire/       # Noise XX + vínculo Ed25519 + Yamux + WS (sin DB/web)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, bóveda cifrada, AI Copilot
│   ├── veldeck-server/     # Plano de control Axum (embebe apps/web)
│   └── veldeck-agent/      # Agente Linux musl de 2.21 MiB (solo proto + wire)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Contenedor Tauri 2 (Modo Local embebe Axum 127.0.0.1:0)
├── deploy/
│   ├── docker/             # Dockerfile.server y compose.server.yaml
│   └── systemd/            # veldeck-agent.service y script A/B con rollback atómico
└── docs/                   # RFCs y 9 READMEs localizados
~~~

## Hoja de ruta

| Fase | Alcance | Estado |
| --- | --- | --- |
| 1 | Protocolo de red (`veldeck-proto` + `veldeck-wire`), `veldeck-agent` y `veldeck-server` independientes, transportes SSH y Agent, PTY interactivo, transferencia de archivos, métricas bajo demanda y benchmarks reales. | **Implementado** |
| 2 | Flujos declarativos de Docker Compose y Caddyfile (edición, diff, validación dry-run, escritura atómica con bloqueo optimista, Git/rollback) e inspección de solo lectura. | **Implementado** |
| 3 | App de escritorio Tauri 2 (modos Local y Remote), AI Ops Copilot, copias en línea SQLite WAL, despliegue Docker/systemd, pipeline SLSA y actualizaciones A/B. | **Implementado** |

## Licencia

[Apache License 2.0](../../LICENSE)
