# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | [日本語](README.ja.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Português](README.pt.md) | [Русский](README.ru.md) | **한국어** | [हिन्दी](README.hi.md)

Veldeck은 클라우드 네트워크, 홈랩, 프라이빗 서브넷의 Linux 호스트를 관리하기 위한 초경량 Rust 컨트롤 플레인 및 리버스 터널 에이전트입니다. Linux 웹 서버 또는 Tauri 2 데스크톱 앱으로 실행할 수 있으며, 각 호스트는 기존 SSH(무설치) 또는 독립적인 `<10 MB` 정적 Linux 에이전트로 연결됩니다.

**상태 — 초기 개발 / RFC 단계.** 이 저장소에는 확정된 아키텍처 명세([RFC-0001](../rfcs/RFC-0001-architecture.md))와 로드맵이 포함되어 있습니다. 리소스 수치는 Phase 1 출시 후 벤치마크로 검증할 설계 목표입니다.

## 왜 Veldeck인가요?

512 MB VPS에서 200 MB 이상을 상시 점유하는 패널은 워크로드 여유를 거의 남기지 않습니다. 서버마다 별도 패널을 두면 로그인·업데이트·포트 관리가 분산되고, CGNAT 뒤 홈 NAS는 노출할 공인 IP조차 없습니다.

Veldeck은 외부 데이터베이스 의존성 없는 단일 컨트롤 플레인으로 관리를 통합합니다:

- **무설치 SSH 모드**: 직접 접근 가능한 호스트에 상주 프로세스를 추가하지 않습니다.
- **초경량 에이전트 모드**: NAT/사설 호스트에서 TCP 443으로 아웃바운드 연결하며 **~5 MB 정적 musl 바이너리**와 **유휴 시 5–10 MB RAM**을 목표로 합니다.
- **파일이 단일 진실 공급원**: Veldeck이나 에이전트가 중단되어도 Compose 스택, 리버스 프록시, systemd 서비스는 기존 슈퍼바이저 아래에서 계속 동작합니다.

## 설계 중인 주요 기능

- **Linux 웹 서버 및 Tauri 2 데스크톱 콘솔.** 웹 UI가 내장된 단일 Linux 바이너리 또는 Docker 컨테이너로 `veldeck-server`를 배포하거나, Windows/macOS/Linux에서 Tauri 2 앱을 **Local Mode**(직접 SSH 및 LAN/VPN용 내장 엔진) 또는 **Remote Client Mode**(원격 `veldeck-server` 연결)로 실행합니다.
- **프록시 친화적 종단간 암호화 에이전트 터널.** 에이전트는 `<30s` keepalive를 갖춘 표준 단방향 HTTPS/WSS(`:443`)로 아웃바운드 연결해 Nginx, Caddy, Cloudflare Tunnel을 매끄럽게 통과합니다. WebSocket 내부에서 장기 **Ed25519** 신원 키에 바인딩된 **Noise XX(X25519)** 상호 핸드셰이크로 E2EE를 제공하고 **Yamux** 다중화와 **Protobuf(`prost`)** 버전 호환 RPC를 지원합니다.
- **파일 우선 선언적 서비스 관리.** 네이티브 파일(`compose.yaml`, `Caddyfile` / Nginx, `systemd` 유닛)이 **유일한 쓰기 진실 공급원**입니다: `편집 -> Diff 미리보기 -> 사전 검증(caddy validate / docker compose config) -> 낙관적 락 원자적 저장 및 Git 커밋 -> 리로드`. Caddy Admin API 같은 런타임 인터페이스는 엄격히 **읽기 전용**입니다.
- **통합 플리트 개요, 웹 터미널, 파일 관리자.** SSH와 Agent 호스트 모두에서 실시간 메트릭, 대화형 PTY(`xterm.js`), 파일 전송을 한 UI로 제공합니다.
- **AI Ops Copilot(Phase 3).** 컨트롤 플레인에서만 실행됩니다(에이전트 비탑재): 읽기 전용 진단 후 변경안과 Diff를 제시하고 운영자 승인을 거쳐 로컬 권한 범위 내에서 적용합니다.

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

`NodeTransport`가 PTY, 파일, 명령 실행, 메트릭을 단일 인터페이스로 통합합니다. 상주 에이전트가 없는 SSH 모드나 Unix 소켓 포워딩이 제한된 `sshd` 등 전송 차이가 있으면 호스트 설치를 강제하지 않고 우아하게 폴백합니다(예: SSH exec 기반 온디맨드 `/proc` 샘플링).

## 에이전트 설계 목표 및 보안 모델

프로토콜의 원자적 변경과 릴리스 정렬을 위해 모노레포에서 개발하지만, **`veldeck-agent`는 `veldeck-server`와 완전히 독립적으로 빌드 및 패키징**됩니다(SQLite·Axum·웹 UI 의존성 제로).

| 목표 | 기대 동작 |
| --- | --- |
| ~5 MB 바이너리 | 독립형 정적 링크 Linux `musl` 바이너리(`opt-level="z"`, LTO, stripped). |
| 유휴 시 5–10 MB RAM | 제한된 비동기 워커, 직접 `/proc` 파싱(`sysinfo` 미사용), `nix` PTY, 온디맨드 스트림. |
| 평상시 디스크 쓰기 제로 | 구독자가 있을 때만 메모리에서 메트릭 샘플링. |
| 인바운드 리스닝 포트 제로 | TCP 443 아웃바운드 WSS 전용(`25s` WS keepalive). |

### 로컬 강제 권한 모드

각 에이전트 호스트가 로컬에서 모드를 고정하며 원격 컨트롤 플레인은 권한을 상승시킬 수 없습니다:

- **`observer`**: 읽기 전용 텔레메트리 및 서비스 상태 조회(셸·파일 쓰기·변경 불가).
- **`container`**: 정책 제한 컨테이너 관리(로컬 허용 디렉터리 내 Compose 작업·로그·조회). 원시 `/var/run/docker.sock` 포워딩은 root와 동등하므로 이 모드에서 **절대 허용되지 않으며**, 격리된 Rootless 런타임이 아닌 한 `--privileged` 및 민감 호스트 마운트를 차단합니다.
- **`full`**: 대화형 PTY, 파일 전송, 네이티브 설정 편집 및 특권 런타임 접근을 포함한 전체 호스트 관리(호스트 Docker 데몬 접근 시 root 동등 권한임을 명시).

### 공급망 신뢰 및 제로 텔레메트리

- **제로 텔레메트리**: `veldeck-server`와 `veldeck-agent` 모두 사용 통계나 숨겨진 외부 통신을 하지 않습니다.
- **검증 가능한 릴리스**: 공식 빌드에는 `SHA256SUMS`, GitHub Artifact Attestations(SLSA provenance) 및 GHCR 이미지가 포함됩니다. [SECURITY.md](../../SECURITY.md) 참고.

## 네트워크 토폴로지 및 NAT 경계

Veldeck은 아웃바운드 WSS :443 리버스 터널로 **단방향 NAT**를 해결하며 ~5 MB 크기와 TCP 443 신뢰성을 지키기 위해 P2P UDP 홀 펀칭이나 공용 릴레이를 포함하지 않습니다.

| 토폴로지 | 연결 방식 |
| --- | --- |
| **공인 컨트롤 플레인 + NAT 노드** | 접근 가능한 VPS에 `veldeck-server` 배포; NAT 에이전트가 WSS :443으로 아웃바운드 연결. |
| **프라이빗 LAN / Overlay VPN(Tailscale, ZeroTier)** | 사설망 내부에서 데스크톱 또는 로컬 서버 실행; 사설 IP로 SSH/Agent 연결. |
| **완전 사설 컨트롤 플레인 + 원격 NAT 노드** | **Cloudflare Tunnel** 또는 `frp`로 노출. 애플리케이션 계층 Noise/Ed25519 E2EE로 엣지 프록시의 복호화를 차단. |

## 저장소 구조 및 기술 스택

~~~text
veldeck/
├── Cargo.toml              # Rust workspace 루트 (Server & Agent 독립 빌드)
├── crates/
│   ├── veldeck-proto/      # Protobuf (.proto) 스키마 및 공유 타입
│   ├── veldeck-wire/       # Noise XX + Ed25519 바인딩 + Yamux (DB/Web 무의존)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, 암호화 자격 증명
│   ├── veldeck-server/     # Axum 웹 컨트롤 플레인 (apps/web 내장)
│   └── veldeck-agent/      # ~5 MB 정적 musl Linux 에이전트 (proto + wire만 의존)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Tauri 2 셸 (Local Mode에서 127.0.0.1:0 Axum 내장)
└── docs/                   # RFC 및 다국어 README
~~~

| 계층 | 계획 스택 |
| --- | --- |
| 와이어 프로토콜 | 표준 WSS `:443` + `snow`(`Noise_XX_25519_ChaChaPoly_BLAKE2s`) + `ed25519-dalek` + `yamux` + `prost`(Protobuf) |
| 컨트롤 플레인 | Rust, Axum, `sqlx`(내장 SQLite WAL), `russh` + `russh-sftp` + `russh-config`, Argon2id + XChaCha20-Poly1305 |
| 에이전트 | Rust(`musl`), 최소 Tokio, `rustls`(`ring`), `nix` PTY, 직접 `/proc` 파서 |
| 데스크톱 및 UI | Tauri 2, React 19, TypeScript, Vite, Tailwind CSS v4, `@xterm/xterm`, CodeMirror 6 |

## 로드맵

| Phase | 계획 범위 |
| --- | --- |
| 1 | 와이어 프로토콜(`veldeck-proto` + `veldeck-wire`), 독립 `veldeck-agent` & `veldeck-server`, SSH/Agent 전송, 대화형 PTY, 파일 전송, 온디맨드 메트릭 및 실측 벤치마크. |
| 2 | 선언적 Docker Compose & Caddyfile 워크플로(편집, Diff, 사전 검증, 낙관적 락 원자적 쓰기, Git 이력/롤백) 및 읽기 전용 런타임 조회. |
| 3 | Tauri 2 데스크톱 앱(Local/Remote), AI Ops Copilot, 백업 워크플로, supervisor 기반 A/B 업데이트. |

## 라이선스

[Apache License 2.0](../../LICENSE)
