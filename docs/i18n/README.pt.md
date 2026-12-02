# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | [日本語](README.ja.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | **Português** | [Русский](README.ru.md) | [한국어](README.ko.md) | [हिन्दी](README.hi.md)

Veldeck é um plano de controle e agente de túnel reverso ultraleve em Rust para gerenciar hosts Linux em nuvem, homelabs e sub-redes privadas. Execute o console como servidor web Linux ou app desktop Tauri 2. Cada host gerenciado conecta-se via SSH existente (sem instalação) ou via um agente Linux estático independente de `<10 MB`.

**Status — Fases 1, 2 e 3 implementadas (`v0.1.0`).** Toda a arquitetura definida em [RFC-0001](../rfcs/RFC-0001-architecture.md) foi implementada e verificada de ponta a ponta: protocolo de túnel reverso criptografado, `veldeck-agent` musl estático independente, `veldeck-server` unificado (SQLite WAL + SSH + Agent Hub + interface React 19 embutida), fluxos declarativos de Docker Compose e Caddyfile com rollback Git, AI Ops Copilot no plano de controle, backups online SQLite WAL, atualizações A/B apoiadas por supervisor e app desktop Tauri 2.

### Benchmarks medidos do `veldeck-agent` (`x86_64-unknown-linux-musl`, Fases 1–3)

| Métrica | Meta | Medido (`v0.1.0`) |
| --- | --- | --- |
| Tamanho do binário musl estático | ~5 MB | **`2.21 MiB`** (`2,315,240 bytes`, `static-pie linked, stripped`) |
| Memória em repouso conectado (`VmRSS`) | 5–10 MB | **`1.94 MiB`** (`1,984 kB`, `RssAnon: 380 kB`, `Threads: 1`) |

## Por que Veldeck?

Em um VPS de 512 MB, um painel residente que consome 200 MB ou mais deixa pouco espaço para as cargas de trabalho. Um painel separado por host fragmenta logins, atualizações e portas abertas, enquanto um NAS doméstico atrás de CGNAT nem sequer possui endereço público.

O Veldeck unifica o gerenciamento em um plano de controle sem banco de dados externo:

- **Modo SSH sem instalação**: não adiciona nenhum processo residente aos hosts alcançáveis.
- **Modo agente ultraleve**: inicia conexão de saída TCP 443 em hosts NAT/privados em um **binário musl estático de `2.21 MiB`** com **`1.94 MiB` de RAM em repouso conectado**.
- **Arquivos continuam sendo a fonte de verdade**: pilhas Compose, proxies reversos e serviços systemd seguem rodando sob seus supervisores mesmo se o Veldeck ou o agente parar.

## Recursos implementados

- **Servidor web Linux e console desktop Tauri 2.** Implante `veldeck-server` como binário único Linux (com UI React 19 embutida) ou contêiner Docker (`deploy/docker/`), ou rode o app Tauri 2 (`apps/desktop/`) em **Modo Local** (motor embutido `127.0.0.1:0` com token Bearer de 256 bits por execução) ou **Modo Cliente Remoto**.
- **Túnel de agente criptografado ponta a ponta amigável a proxies.** Agentes conectam via HTTPS/WSS (`:443`) padrão com keepalives de `25s`, atravessando Nginx, Caddy e Cloudflare Tunnel sem problemas. Dentro do WebSocket, um handshake mútuo **Noise XX (X25519)** vinculado a chaves **Ed25519** garante E2EE, com **Yamux** e **Protobuf (`prost`)**.
- **Gerenciamento declarativo focado em arquivos.** Arquivos nativos (`compose.yaml`, `Caddyfile`) são a **única fonte de verdade de escrita**: editar -> diff ao vivo -> validar (`docker compose config` / `caddy validate`) -> gravação atômica com bloqueio otimista e commit Git -> recarregar, mais rollback Git em um clique. A Caddy Admin API (`127.0.0.1:2019`) é estritamente **GET somente leitura**.
- **Visão unificada, terminal web e gerenciador de arquivos.** Métricas `/proc` em tempo real, terminais PTY interativos (`xterm.js`) e edição/transferência de arquivos com bloqueio otimista SHA-256 em hosts SSH e Agent.
- **AI Ops Copilot, backups online e atualizações A/B.** Copilot roda estritamente em `veldeck-core` (nunca no agente): diagnóstico somente leitura -> proposta diff -> aprovação humana. Inclui snapshots SQLite WAL (`VACUUM INTO`) e staging A/B verificado por SHA-256 (`veldeck-agent stage-update` + [veldeck-agent-ab-switch.sh](../../deploy/systemd/veldeck-agent-ab-switch.sh)).

## Início rápido

```bash
# 1. Compilar a UI web e iniciar veldeck-server
cd apps/web && npm ci && npm run build && cd ../..
VELDECK_BIND="0.0.0.0:8080" VELDECK_DATA_DIR="./data" VELDECK_PUBLIC_URL="http://localhost:8080" \
  cargo run --release -p veldeck-server

# Ou implantar com Docker Compose:
docker compose -f deploy/docker/compose.server.yaml up -d --build

# 2. Compilar veldeck-agent (musl estático):
cargo build --release --target x86_64-unknown-linux-musl -p veldeck-agent
```

## Visão geral da arquitetura

~~~text
 App desktop Tauri 2 (Local / Remote)      Servidor web Linux (binário único / Docker)
 Windows / macOS / Linux                   Navegador HTTPS (direto / Nginx / CF Tunnel)
             |                                               |
             +----------- Interface web compartilhada -------+
                                    |
                             Motor central Rust
                                    |
                              NodeTransport
                          /                   \
                 SSH via russh           Listener de túnel reverso
                       |                  ^  WSS :443 -> Noise XX/Ed25519 -> Yamux -> Protobuf
                       v                  |  iniciado de saída pelo agente
                   Host SSH             veldeck-agent em host Linux NAT / privado
~~~

## Modelo de segurança do agente

**`veldeck-agent` é compilado e empacotado de forma totalmente independente** de `veldeck-server` (zero SQLite, zero Axum, zero dependências de UI).

| Propriedade | Comportamento implementado |
| --- | --- |
| Binário de `2.21 MiB` | Binário estático Linux `musl` independente (`opt-level="z"`, LTO, stripped). |
| `1.94 MiB` RAM em repouso | Runtime Tokio single-thread, parser direto de `/proc` (sem `sysinfo`), PTY com `nix` e fluxos sob demanda. |
| Zero gravações em disco em repouso | Métricas amostradas em memória apenas com assinantes ativos. |
| Zero portas de entrada abertas | Apenas WSS de saída em TCP 443 com keepalives WS de `25s`. |

### Modos de capacidade aplicados localmente

- **`observer`**: telemetria e status somente leitura (sem shell, sem escrita de arquivos, sem alterações).
- **`container`**: gerenciamento de contêineres filtrado por política (Compose restrito a diretórios permitidos localmente). O encaminhamento bruto de `/var/run/docker.sock` **nunca** é permitido; a validação estática bloqueia `privileged: true`, `pid: host`, `network_mode: host` e montagens sensíveis do host.
- **`full`**: administração completa do host, incluindo PTY interativo, arquivos, edição de configs nativas e acesso privilegiado a runtimes.

### Confiança na cadeia de suprimentos e zero telemetria

- **Zero telemetria**: nem `veldeck-server` nem `veldeck-agent` enviam análises ou tráfego oculto.
- **Releases verificáveis**: [release.yml](../../.github/workflows/release.yml) publica `SHA256SUMS` e GitHub Artifact Attestations (SLSA provenance) para tags `v*`, `agent-v*` e `server-v*`. Veja [SECURITY.md](../../SECURITY.md).

## Topologia de rede e fronteira de NAT

| Topologia | Como se conecta |
| --- | --- |
| **Plano de controle público + nós NAT** | Implante `veldeck-server` em qualquer VPS acessível; agentes NAT conectam via WSS :443. |
| **LAN privada / Overlay VPN (Tailscale, ZeroTier)** | Execute o app desktop ou servidor local na rede privada; conecte via SSH ou agente por IPs privados. |
| **Plano de controle totalmente privado + nós NAT remotos** | Exponha o plano de controle via **Cloudflare Tunnel** ou `frp`. A criptografia E2EE Noise/Ed25519 impede proxies de ler o tráfego. |

## Estrutura do repositório

~~~text
veldeck/
├── Cargo.toml              # Raiz workspace Rust (builds separados de server e agent)
├── crates/
│   ├── veldeck-proto/      # Schemas Protobuf (.proto) e tipos compartilhados
│   ├── veldeck-wire/       # Noise XX + vínculo Ed25519 + Yamux + WS (sem DB/web)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, cofre criptografado, AI Copilot
│   ├── veldeck-server/     # Plano de controle Axum (embute apps/web)
│   └── veldeck-agent/      # Agente Linux musl de 2.21 MiB (apenas proto + wire)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Shell Tauri 2 (Modo Local embute Axum 127.0.0.1:0)
├── deploy/
│   ├── docker/             # Dockerfile.server e compose.server.yaml
│   └── systemd/            # veldeck-agent.service e script A/B com rollback atômico
└── docs/                   # RFCs e 9 READMEs traduzidos
~~~

## Roteiro

| Fase | Escopo | Status |
| --- | --- | --- |
| 1 | Protocolo (`veldeck-proto` + `veldeck-wire`), `veldeck-agent` e `veldeck-server` independentes, transportes SSH e Agent, PTY interativo, arquivos, métricas sob demanda e benchmarks reais. | **Implementado** |
| 2 | Fluxos declarativos de Docker Compose e Caddyfile (edição, diff, validação dry-run, gravação atômica com bloqueio otimista, histórico/rollback Git) e inspeção somente leitura. | **Implementado** |
| 3 | App desktop Tauri 2 (Local e Remote), AI Ops Copilot, backups online SQLite WAL, deploy Docker/systemd, pipeline SLSA e atualizações A/B. | **Implementado** |

## Licença

[Apache License 2.0](../../LICENSE)
