# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | [日本語](README.ja.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | **Português** | [Русский](README.ru.md) | [한국어](README.ko.md) | [हिन्दी](README.hi.md)

Veldeck é um plano de controle e agente de túnel reverso ultraleve em Rust para gerenciar hosts Linux em nuvem, homelabs e sub-redes privadas. Execute o console como servidor web Linux ou app desktop Tauri 2. Cada host gerenciado conecta-se via SSH existente (sem instalação) ou via um agente Linux estático independente de `<10 MB`.

**Status — Desenvolvimento inicial / Fase RFC.** Este repositório contém a especificação de arquitetura finalizada ([RFC-0001](../rfcs/RFC-0001-architecture.md)) e o roteiro. Os números de recursos são metas de projeto aguardando benchmarks na entrega da Fase 1.

## Por que Veldeck?

Em um VPS de 512 MB, um painel residente que consome 200 MB ou mais deixa pouco espaço para as cargas de trabalho. Um painel separado por host fragmenta logins, atualizações e portas abertas, enquanto um NAS doméstico atrás de CGNAT nem sequer possui endereço público.

O Veldeck unifica o gerenciamento em um plano de controle sem banco de dados externo:

- **Modo SSH sem instalação**: não adiciona nenhum processo residente aos hosts alcançáveis.
- **Modo agente ultraleve**: inicia conexão de saída TCP 443 em hosts NAT/privados visando um **binário musl estático de ~5 MB** e **5–10 MB de RAM em repouso**.
- **Arquivos continuam sendo a fonte de verdade**: pilhas Compose, proxies reversos e serviços systemd seguem rodando sob seus supervisores mesmo se o Veldeck ou o agente parar.

## Principais recursos em desenvolvimento

- **Servidor web Linux e console desktop Tauri 2.** Implante `veldeck-server` como binário único Linux (com UI web embutida) ou contêiner Docker, ou rode o app desktop Tauri 2 no Windows, macOS ou Linux em **Modo Local** (motor embutido para SSH direto e hosts LAN/VPN) ou **Modo Cliente Remoto** (conectando a um `veldeck-server` acessível).
- **Túnel de agente criptografado ponta a ponta amigável a proxies.** Agentes conectam via HTTPS/WSS (`:443`) padrão com keepalives `<30s`, atravessando Nginx, Caddy e Cloudflare Tunnel sem problemas. Dentro do WebSocket, um handshake mútuo **Noise XX (X25519)** vinculado a chaves de identidade **Ed25519** garante E2EE, com **Yamux** multiplexando fluxos e **Protobuf (`prost`)** garantindo compatibilidade entre versões.
- **Gerenciamento declarativo focado em arquivos.** Arquivos nativos (`compose.yaml`, `Caddyfile` / Nginx, units `systemd`) são a **única fonte de verdade de escrita**: editar -> pré-visualizar diff -> validar (`caddy validate` / `docker compose config`) -> gravação atômica com bloqueio otimista e commit Git -> recarregar. APIs de runtime como Caddy Admin API são estritamente **somente leitura**.
- **Visão unificada, terminal web e gerenciador de arquivos.** Inspecione métricas em tempo real, abra terminais PTY interativos (`xterm.js`) e transfira arquivos em hosts SSH e Agent pela mesma interface.
- **AI Ops Copilot (Fase 3).** Roda estritamente no plano de controle (nunca no agente): inicia com diagnósticos somente leitura, apresenta mudanças com diff e aguarda aprovação respeitando as permissões locais do nó.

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

`NodeTransport` fornece uma interface única para PTY, arquivos, comandos e métricas. Onde os transportes diferem (SSH sem agente residente ou `sshd` bloqueando Unix sockets), o motor faz fallback gracioso (ex.: leitura sob demanda de `/proc` via SSH exec).

## Metas e modelo de segurança do agente

Embora desenvolvido em um único monorepo para evolução atômica do protocolo e releases alinhados, **`veldeck-agent` é compilado e empacotado de forma totalmente independente** de `veldeck-server` (zero SQLite, zero Axum, zero dependências de UI).

| Meta | Comportamento esperado |
| --- | --- |
| Binário de ~5 MB | Binário estático Linux `musl` independente (`opt-level="z"`, LTO, stripped). |
| 5–10 MB RAM em repouso | Threads async limitadas, parser direto de `/proc` (sem `sysinfo`), PTY com `nix` e fluxos sob demanda. |
| Zero gravações em disco em repouso | Métricas amostradas em memória apenas com assinantes ativos. |
| Zero portas de entrada abertas | Apenas WSS de saída em TCP 443 com keepalives WS de `25s`. |

### Modos de capacidade aplicados localmente

Cada host seleciona localmente um modo que o plano de controle remoto nunca pode elevar:

- **`observer`**: telemetria e status somente leitura (sem shell, sem escrita de arquivos, sem alterações).
- **`container`**: gerenciamento de contêineres filtrado por política (Compose restrito a diretórios permitidos localmente). O encaminhamento bruto de `/var/run/docker.sock` **nunca** é permitido neste modo porque equivale a root; `--privileged` e montagens sensíveis do host são bloqueados, salvo runtime rootless isolado.
- **`full`**: administração completa do host, incluindo PTY interativo, arquivos, edição de configs nativas e acesso privilegiado a runtimes (equivalente a root para o daemon Docker).

### Confiança na cadeia de suprimentos e zero telemetria

- **Zero telemetria**: nem `veldeck-server` nem `veldeck-agent` enviam análises ou tráfego oculto.
- **Releases verificáveis**: builds oficiais publicarão `SHA256SUMS`, GitHub Artifact Attestations (SLSA provenance) e imagens no GHCR. Veja [SECURITY.md](../../SECURITY.md).

## Topologia de rede e fronteira de NAT

O Veldeck resolve o **NAT unilateral** via túneis reversos WSS :443 e evita intencionalmente P2P UDP hole punching e relays públicos.

| Topologia | Como se conecta |
| --- | --- |
| **Plano de controle público + nós NAT** | Implante `veldeck-server` em qualquer VPS acessível; agentes NAT conectam via WSS :443. |
| **LAN privada / Overlay VPN (Tailscale, ZeroTier)** | Execute o app desktop ou servidor local na rede privada; conecte via SSH ou agente por IPs privados. |
| **Plano de controle totalmente privado + nós NAT remotos** | Exponha o plano de controle via **Cloudflare Tunnel** ou `frp`. A criptografia E2EE Noise/Ed25519 na camada de aplicação impede proxies de ler o tráfego. |

## Estrutura do repositório e stack

~~~text
veldeck/
├── Cargo.toml              # Raiz workspace Rust (builds separados de server e agent)
├── crates/
│   ├── veldeck-proto/      # Schemas Protobuf (.proto) e tipos compartilhados
│   ├── veldeck-wire/       # Noise XX + vínculo Ed25519 + Yamux (sem DB/web)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, cofre criptografado
│   ├── veldeck-server/     # Plano de controle Axum (embute apps/web)
│   └── veldeck-agent/      # Agente Linux musl ~5 MB (apenas proto + wire)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Shell Tauri 2 (Modo Local embute Axum 127.0.0.1:0)
└── docs/                   # RFCs e READMEs traduzidos
~~~

| Camada | Stack planejada |
| --- | --- |
| Protocolo de rede | WSS `:443` + `snow` (`Noise_XX_25519_ChaChaPoly_BLAKE2s`) + `ed25519-dalek` + `yamux` + `prost` (Protobuf) |
| Plano de controle | Rust, Axum, `sqlx` (SQLite WAL embutido), `russh` + `russh-sftp` + `russh-config`, Argon2id + XChaCha20-Poly1305 |
| Agente | Rust (`musl`), Tokio mínimo, `rustls` (`ring`), PTY `nix`, parser `/proc` direto |
| Desktop e UI | Tauri 2, React 19, TypeScript, Vite, Tailwind CSS v4, `@xterm/xterm`, CodeMirror 6 |

## Roteiro

| Fase | Escopo planejado |
| --- | --- |
| 1 | Protocolo (`veldeck-proto` + `veldeck-wire`), `veldeck-agent` e `veldeck-server` independentes, transportes SSH e Agent, PTY interativo, arquivos, métricas sob demanda e benchmarks reais. |
| 2 | Fluxos declarativos de Docker Compose e Caddyfile (edição, diff, validação dry-run, gravação atômica com bloqueio otimista, histórico/rollback Git) e inspeção somente leitura. |
| 3 | App desktop Tauri 2 (Local e Remote), AI Ops Copilot, backups e atualizações A/B apoiadas por supervisor. |

## Licença

[Apache License 2.0](../../LICENSE)
