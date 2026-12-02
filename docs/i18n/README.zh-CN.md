# Veldeck

[English](../../README.md) | **简体中文** | [Español](README.es.md) | [日本語](README.ja.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Português](README.pt.md) | [Русский](README.ru.md) | [한국어](README.ko.md) | [हिन्दी](README.hi.md)

Veldeck 是一个超轻量级的 Rust 控制平面与反向隧道代理，用于统一管理云服务器、Homelab 和私有子网中的 Linux 主机。既可作为 Linux Web 服务运行，也可作为 Tauri 2 桌面端运行；每台被控主机既可通过现有 SSH 零安装接入，也可通过独立的 `<10 MB` 静态 Linux Agent 回连。

**当前状态 — 早期开发 / RFC 阶段。** 本仓库包含已定型的架构规范（[RFC-0001](../rfcs/RFC-0001-architecture.md)）与路线图；文中资源占用数值为设计目标，将在 Phase 1 交付后发布实测基准。

## 为什么选择 Veldeck？

在 512 MB 内存的 VPS 上，一个常驻 200 MB 以上内存的传统运维面板几乎挤占了全部业务空间；每台机器各装一套面板也会割裂登录、升级与端口防护；而位于运营商级 NAT（CGNAT）后的家庭 NAS 甚至没有可暴露的公网 IP。

Veldeck 将多主机运维统一到一个零外部数据库依赖的控制平面中：

- **零安装 SSH 模式**：对可直连主机不引入任何常驻进程。
- **超轻量 Agent 模式**：从 NAT/私网主机经 TCP 443 主动出站回连，目标体积为 **~5 MB 静态 musl 二进制**、空闲内存 **5–10 MB**。
- **文件即单一事实来源**：即使 Veldeck 或 Agent 停止，Docker Compose 服务栈、反向代理与 systemd 服务仍在各自管理器下照常运行。

## 核心规划特性

- **Linux Web 服务与 Tauri 2 桌面控制台。** `veldeck-server` 可作为内嵌 Web UI 的单二进制文件或 Docker 容器部署在 Linux 上；Tauri 2 桌面端支持 Windows、macOS、Linux，并提供 **本地模式（Local Mode）**（内嵌引擎，直连 SSH 与局域网/VPN 主机）与 **远程客户端模式（Remote Client Mode）**（连接可达的 `veldeck-server`）。
- **反代友好的端到端加密 Agent 隧道。** Agent 外层采用标准单向 HTTPS/WSS（`:443`）并内置 `<30s` WebSocket 心跳，稳定穿透 Nginx、Caddy 与 Cloudflare Tunnel；内层通过绑定长期 **Ed25519** 身份密钥的 **Noise XX（X25519）** 双向握手实现端到端加密，并由 **Yamux** 多路复用逻辑流、**Protobuf（`prost`）** 保障跨版本协议兼容演进。
- **声明式、文件优先的服务管理。** 宿主机原生文件（`compose.yaml`、`Caddyfile` / Nginx 配置、`systemd` unit）是**唯一写入事实来源**：编辑 -> Diff 预览 -> 语法预检（`caddy validate` / `docker compose config`）-> 乐观锁原子写入与 Git 提交 -> 重载生效。Caddy Admin API 等运行时接口**仅用于只读观测**，防止配置漂移与注释丢失。
- **统一节点总览、Web 终端与文件管理。** 无论底层走 SSH 还是 Agent，均在同一界面内查看实时指标、打开交互式 PTY 终端（`xterm.js`）并传输文件。
- **AI Ops Copilot（Phase 3）。** 严格运行在控制平面内（绝不植入 Agent 端）：先做只读诊断，展示拟议变更与 Diff，经操作者审批后再在节点本地权限内执行。

## 架构概览

~~~text
 Tauri 2 桌面端 (Local / Remote)          Linux Web 服务端 (单二进制 / Docker)
 Windows / macOS / Linux                  HTTPS 浏览器 (直连 / Nginx / CF Tunnel)
             |                                               |
             +------------------ 共享 Web UI -----------------+
                                    |
                              Rust 核心引擎
                                    |
                              NodeTransport
                          /                   \
                 SSH (russh)             反向隧道监听
                       |                  ^  WSS :443 -> Noise XX/Ed25519 -> Yamux -> Protobuf
                       v                  |  由 Agent 主动出站发起
                   SSH 主机             NAT / 私网 Linux 主机上的 veldeck-agent
~~~

`NodeTransport` 为 PTY、文件操作、命令执行与指标采集提供统一接口。针对传输方式差异（如 SSH 模式无常驻 Agent 或受限 `sshd` 禁用 Unix Socket 转发），引擎会优雅降级（如经 SSH exec 按需读取 `/proc`），不强制在宿主机安装组件。

## Agent 设计目标与安全模型

虽然为了协议原子同步与版本对齐采用单仓库开发，但 **`veldeck-agent` 与 `veldeck-server` 完全独立编译打包**（零 SQLite、零 Axum、零前端依赖）。

| 目标 | 预期行为 |
| --- | --- |
| ~5 MB 二进制 | 独立静态链接 Linux `musl` 单文件（`opt-level="z"`、LTO、strip）。 |
| 5–10 MB 空闲内存 | 受控异步工作线程、直接解析 `/proc`（摒弃 `sysinfo` 进程表膨胀）、`nix` PTY 与按需流。 |
| 稳态零磁盘写入 | 仅在有订阅者时内存采样推流；仅显式文件编辑、传输与更新写盘。 |
| 零入站监听端口 | 仅出站 TCP 443 WSS；内置 `25s` WS 心跳穿透 Nginx、Caddy 与 Cloudflare Tunnel。 |

### 本地强约束能力模式

每台 Agent 主机在本地锁定一种模式，远程控制平面无法越权提权：

- **`observer`**：只读宿主机遥测与只读服务状态（无终端、无写入、无变更）。
- **`container`**：受策略限定的容器管理（仅限本地白名单目录的 Compose 生命周期、日志与检查）。此模式**绝不允许**裸透传 `/var/run/docker.sock`（原始 Docker Socket 等同于 Root 权限）；除非显式运行在隔离 Rootless 运行时，否则拦截 `--privileged` 与敏感宿主机目录挂载。
- **`full`**：完整宿主机管理，包括交互式 PTY、文件传输、原生配置编辑与特权运行时访问（明确等同于宿主机 Docker Root 权限）。

### 供应链信任与零遥测

- **零遥测**：`veldeck-server` 与 `veldeck-agent` 均不回传任何统计或遥测数据。
- **可验证构建**：官方版本将同步发布 `SHA256SUMS`、GitHub Artifact Attestations（SLSA 构建溯源证明）与 GHCR 容器镜像。详见 [SECURITY.md](../../SECURITY.md)。

## 网络拓扑与 NAT 边界

Veldeck 通过出站 WSS :443 反向隧道解决**单边 NAT**（被控节点位于 NAT/CGNAT 后且零开放入站端口）。为守住 ~5 MB 体积与 TCP 443 的确定性可靠性，项目明确不内置 P2P UDP 打洞与公共中继。

| 部署拓扑 | 连接方式 |
| --- | --- |
| **公网控制平面 + NAT 节点** | 将 `veldeck-server` 部署在任意可达 VPS；NAT Agent 经 WSS :443 主动回连。 |
| **私有局域网 / Overlay VPN（Tailscale、ZeroTier）** | 在私网内运行桌面端或本地服务端，通过私网 IP 以 SSH 或 Agent 接入。 |
| **全内网控制平面 + 远程 NAT 节点** | 通过 **Cloudflare Tunnel** 或 `frp` 暴露私网控制平面。应用层 Noise/Ed25519 端到端加密确保边缘代理无法读取终端或文件明文。 |

## 仓库结构与技术栈

~~~text
veldeck/
├── Cargo.toml              # Rust workspace 根目录（Server 与 Agent 独立编译）
├── crates/
│   ├── veldeck-proto/      # Protobuf (.proto) 定义与共享线缆类型
│   ├── veldeck-wire/       # Noise XX + Ed25519 绑定 + Yamux 帧层（零 DB/Web 依赖）
│   ├── veldeck-core/       # NodeTransport、russh、SQLite WAL、静态加密凭据
│   ├── veldeck-server/     # Axum Web 控制平面（内嵌 apps/web 静态资源）
│   └── veldeck-agent/      # ~5 MB 静态 musl Linux Agent（仅依赖 proto + wire）
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Tauri 2 桌面壳（Local 模式内嵌 127.0.0.1:0 Axum）
└── docs/                   # RFC 设计文档与多语言 README
~~~

| 层级 | 规划技术栈 |
| --- | --- |
| 线缆协议 | 标准 WSS `:443` + `snow`（`Noise_XX_25519_ChaChaPoly_BLAKE2s`）+ `ed25519-dalek` + `yamux` + `prost`（Protobuf） |
| 控制平面 | Rust、Axum、`sqlx`（内置 SQLite WAL）、`russh` + `russh-sftp` + `russh-config`、Argon2id + XChaCha20-Poly1305 |
| Agent | Rust（`musl`）、精简 Tokio、`rustls`（`ring`）、`nix` PTY、直接 `/proc` 解析器 |
| 桌面端与 UI | Tauri 2、React 19、TypeScript、Vite、Tailwind CSS v4、`@xterm/xterm`、CodeMirror 6 |

## 路线图

| 阶段 | 规划范围 |
| --- | --- |
| 1 | 线缆协议（`veldeck-proto` + `veldeck-wire`）、独立 `veldeck-agent` 与 `veldeck-server`、SSH 与 Agent 传输层、交互式 PTY、文件传输、按需指标与真实体积/RSS 基准测试。 |
| 2 | 声明式 Docker Compose 与 Caddyfile 工作流（编辑、Diff 预览、语法预检、乐观锁原子落盘、Git 历史/回滚）及只读运行态状态观测。 |
| 3 | Tauri 2 桌面应用（Local 与 Remote 模式）、AI Ops Copilot、备份工作流及依托 supervisor 的 A/B Agent 更新。 |

## 许可证

[Apache License 2.0](../../LICENSE)
