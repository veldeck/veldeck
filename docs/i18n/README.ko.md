# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | [日本語](README.ja.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Português](README.pt.md) | [Русский](README.ru.md) | **한국어** | [हिन्दी](README.hi.md)

Veldeck은 클라우드 네트워크, 홈랩, 프라이빗 서브넷의 Linux 호스트를 관리하기 위한 초경량 Rust 컨트롤 플레인 및 리버스 터널 에이전트입니다. Linux 웹 서버 또는 Tauri 2 데스크톱 앱으로 실행할 수 있으며, 각 호스트는 기존 SSH(무설치) 또는 독립적인 `<10 MB` 정적 Linux 에이전트로 연결됩니다.

**상태 — Phase 1, 2, 3 전체 구현 및 검증 완료 (`v0.1.0`).** [RFC-0001](../rfcs/RFC-0001-architecture.md)에 정의된 전체 아키텍처가 구현되어 엔드투엔드 검증을 마쳤습니다: E2EE 리버스 터널 프로토콜, 독립 정적 musl `veldeck-agent`, 통합 `veldeck-server`(SQLite WAL + SSH + Agent Hub + React 19 내장 UI), Git 롤백이 포함된 선언적 Docker Compose/Caddyfile 워크플로, 컨트롤 플레인 AI Ops Copilot, SQLite WAL 온라인 백업, systemd 기반 A/B 업데이트 및 Tauri 2 데스크톱 셸.

### `veldeck-agent` 실측 벤치마크 (`x86_64-unknown-linux-musl`, Phase 1–3 포함)

| 지표 | 목표 | 실측 (`v0.1.0`) |
| --- | --- | --- |
| 정적 musl 바이너리 크기 | ~5 MB | **`2.21 MiB`** (`2,315,240 bytes`, `static-pie linked, stripped`) |
| 연결 유휴 메모리 (`VmRSS`) | 5–10 MB | **`1.94 MiB`** (`1,984 kB`, `RssAnon: 380 kB`, `Threads: 1`) |

## 왜 Veldeck인가요?

512 MB VPS에서 200 MB 이상을 상시 점유하는 패널은 워크로드 여유를 거의 남기지 않습니다. 서버마다 별도 패널을 두면 로그인·업데이트·포트 관리가 분산되고, CGNAT 뒤 홈 NAS는 노출할 공인 IP조차 없습니다.

Veldeck은 외부 데이터베이스 의존성 없는 단일 컨트롤 플레인으로 관리를 통합합니다:

- **무설치 SSH 모드**: 직접 접근 가능한 호스트에 상주 프로세스를 추가하지 않습니다.
- **초경량 에이전트 모드**: NAT/사설 호스트에서 TCP 443으로 아웃바운드 연결하며 실측 **`2.21 MiB` 정적 musl 바이너리**와 연결 유휴 **`1.94 MiB` RAM**을 달성했습니다.
- **파일이 단일 진실 공급원**: Veldeck이나 에이전트가 중단되어도 Compose 스택, 리버스 프록시, systemd 서비스는 기존 슈퍼바이저 아래에서 계속 동작합니다.

## 구현된 주요 기능

- **Linux 웹 서버 및 Tauri 2 데스크톱 콘솔.** React 19 UI가 내장된 단일 Linux 바이너리 또는 Docker 컨테이너(`deploy/docker/`)로 `veldeck-server`를 배포하거나, Tauri 2 앱(`apps/desktop/`)을 **Local Mode**(실행별 256-bit Bearer 토큰이 적용된 `127.0.0.1:0` 내장 엔진) 또는 **Remote Client Mode**로 실행합니다.
- **프록시 친화적 종단간 암호화 에이전트 터널.** 에이전트는 `25s` keepalive를 갖춘 표준 단방향 HTTPS/WSS(`:443`)로 아웃바운드 연결해 Nginx, Caddy, Cloudflare Tunnel을 매끄럽게 통과합니다. WebSocket 내부에서 **Ed25519** 신원 키에 바인딩된 **Noise XX(X25519)** 핸드셰이크로 E2EE를 제공하고 **Yamux**와 **Protobuf(`prost`)**로 다중화·호환성을 보장합니다.
- **파일 우선 선언적 서비스 관리.** 네이티브 파일(`compose.yaml`, `Caddyfile`)이 **유일한 쓰기 진실 공급원**입니다: `편집 -> 실시간 Diff -> 사전 검증(docker compose config / caddy validate) -> 낙관적 락 원자적 저장 및 Git 커밋 -> 리로드/적용` 및 원클릭 Git 롤백. Caddy Admin API(`127.0.0.1:2019`)는 엄격히 **읽기 전용 GET**입니다.
- **통합 플리트 개요, 웹 터미널, 파일 관리자.** SSH와 Agent 호스트 모두에서 실시간 `/proc` 메트릭, 대화형 PTY(`xterm.js`), SHA-256 낙관적 락 파일 편집을 한 UI로 제공합니다.
- **AI Ops Copilot, 온라인 백업, A/B 업데이트.** Copilot은 `veldeck-core`에서만 실행됩니다(에이전트 비탑재): 읽기 전용 진단 -> Diff 제안 -> 운영자 승인 후 적용. SQLite WAL 온라인 스냅샷(`VACUUM INTO`)과 SHA-256 검증 A/B 스테이징(`veldeck-agent stage-update` + [veldeck-agent-ab-switch.sh](../../deploy/systemd/veldeck-agent-ab-switch.sh))을 포함합니다.

## 빠른 시작

```bash
# 1. 웹 UI 빌드 후 veldeck-server 실행
cd apps/web && npm ci && npm run build && cd ../..
VELDECK_BIND="0.0.0.0:8080" VELDECK_DATA_DIR="./data" VELDECK_PUBLIC_URL="http://localhost:8080" \
  cargo run --release -p veldeck-server

# 또는 Docker Compose 배포:
docker compose -f deploy/docker/compose.server.yaml up -d --build

# 2. 정적 musl veldeck-agent 빌드:
cargo build --release --target x86_64-unknown-linux-musl -p veldeck-agent
```

## 아키텍처 개요

~~~text
 Tauri 2 데스크톱 앱 (Local / Remote)       Linux 웹 서버 (단일 바이너리 / Docker)
 Windows / macOS / Linux                    HTTPS 브라우저 (직접 / Nginx / CF Tunnel)
             |                                               |
             +------------------ 공통 Web UI -----------------+
                                    |
                              Rust 코어 엔진
                                    |
                              NodeTransport
                          /                   \
                 russh 기반 SSH          리버스 터널 리스너
                       |                  ^  WSS :443 -> Noise XX/Ed25519 -> Yamux -> Protobuf
                       v                  |  에이전트가 아웃바운드 연결
                   SSH 호스트           NAT / 사설 Linux 호스트의 veldeck-agent
~~~

## 에이전트 보안 모델

**`veldeck-agent`는 `veldeck-server`와 완전히 독립적으로 빌드 및 패키징**됩니다(SQLite·Axum·웹 UI 의존성 제로).

| 특성 | 구현 동작 |
| --- | --- |
| `2.21 MiB` 바이너리 | 독립형 정적 링크 Linux `musl` 바이너리(`opt-level="z"`, LTO, stripped). |
| 유휴 시 `1.94 MiB` RAM | 싱글스레드 Tokio, 직접 `/proc` 파싱(`sysinfo` 미사용), `nix` PTY, 온디맨드 스트림. |
| 평상시 디스크 쓰기 제로 | 구독자가 있을 때만 메모리에서 메트릭 샘플링. |
| 인바운드 리스닝 포트 제로 | TCP 443 아웃바운드 WSS 전용(`25s` WS keepalive). |

### 로컬 강제 권한 모드

- **`observer`**: 읽기 전용 텔레메트리 및 서비스 상태 조회(셸·파일 쓰기·변경 불가).
- **`container`**: 정책 제한 컨테이너 관리(로컬 허용 디렉터리 내 Compose 작업·로그·조회). 원시 `/var/run/docker.sock` 포워딩은 **절대 허용되지 않으며**, 정적 정책 검증이 `privileged: true`, `pid: host`, `network_mode: host` 및 민감 호스트 마운트를 차단합니다.
- **`full`**: 대화형 PTY, 파일 전송, 네이티브 설정 편집 및 특권 런타임 접근을 포함한 전체 호스트 관리.

### 공급망 신뢰 및 제로 텔레메트리

- **제로 텔레메트리**: `veldeck-server`와 `veldeck-agent` 모두 사용 통계나 숨겨진 외부 통신을 하지 않습니다.
- **검증 가능한 릴리스**: [release.yml](../../.github/workflows/release.yml)이 `v*`, `agent-v*`, `server-v*` 태그용 `SHA256SUMS`와 GitHub Artifact Attestations(SLSA provenance)를 게시합니다. [SECURITY.md](../../SECURITY.md) 참고.

## 네트워크 토폴로지 및 NAT 경계

| 토폴로지 | 연결 방식 |
| --- | --- |
| **공인 컨트롤 플레인 + NAT 노드** | 접근 가능한 VPS에 `veldeck-server` 배포; NAT 에이전트가 WSS :443으로 아웃바운드 연결. |
| **프라이빗 LAN / Overlay VPN(Tailscale, ZeroTier)** | 사설망 내부에서 데스크톱 또는 로컬 서버 실행; 사설 IP로 SSH/Agent 연결. |
| **완전 사설 컨트롤 플레인 + 원격 NAT 노드** | **Cloudflare Tunnel** 또는 `frp`로 노출. 애플리케이션 계층 Noise/Ed25519 E2EE로 엣지 프록시의 복호화를 차단. |

## 저장소 구조

~~~text
veldeck/
├── Cargo.toml              # Rust workspace 루트 (Server & Agent 독립 빌드)
├── crates/
│   ├── veldeck-proto/      # Protobuf (.proto) 스키마 및 공유 타입
│   ├── veldeck-wire/       # Noise XX + Ed25519 바인딩 + Yamux + WS (DB/Web 무의존)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, 암호화 볼트, AI Copilot
│   ├── veldeck-server/     # Axum 웹 컨트롤 플레인 (apps/web 내장)
│   └── veldeck-agent/      # 2.21 MiB 정적 musl Linux 에이전트 (proto + wire만 의존)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Tauri 2 셸 (Local Mode에서 127.0.0.1:0 Axum 내장)
├── deploy/
│   ├── docker/             # Dockerfile.server 및 compose.server.yaml
│   └── systemd/            # veldeck-agent.service 및 A/B 원자적 롤백 스크립트
└── docs/                   # RFC 및 9개 언어 README
~~~

## 로드맵

| Phase | 범위 | 상태 |
| --- | --- | --- |
| 1 | 와이어 프로토콜(`veldeck-proto` + `veldeck-wire`), 독립 `veldeck-agent` & `veldeck-server`, SSH/Agent 전송, 대화형 PTY, 파일 전송, 온디맨드 메트릭 및 실측 벤치마크. | **구현 완료** |
| 2 | 선언적 Docker Compose & Caddyfile 워크플로(편집, Diff, 사전 검증, 낙관적 락 원자적 쓰기, Git 이력/롤백) 및 읽기 전용 런타임 조회. | **구현 완료** |
| 3 | Tauri 2 데스크톱 앱(Local/Remote), AI Ops Copilot, SQLite WAL 온라인 백업, Docker/systemd 배포, SLSA 릴리스, supervisor 기반 A/B 업데이트. | **구현 완료** |

## 라이선스

[Apache License 2.0](../../LICENSE)
