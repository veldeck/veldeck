# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | **日本語** | [Deutsch](README.de.md) | [Français](README.fr.md) | [Português](README.pt.md) | [Русский](README.ru.md) | [한국어](README.ko.md) | [हिन्दी](README.hi.md)

Veldeck は、クラウドネットワーク、ホームラボ、プライベートサブネット上の Linux ホストを管理するための超軽量 Rust 製コントロールプレーン＆リバーストンネルエージェントです。Linux Web サーバーまたは Tauri 2 デスクトップアプリとして動作し、各ホストは既存 SSH（ゼロインストール）または独立した `<10 MB` の静的 Linux エージェント経由で接続します。

**ステータス — Phase 1・2・3 すべて実装・検証完了（`v0.1.0`）。** [RFC-0001](../rfcs/RFC-0001-architecture.md) で定めた全体アーキテクチャを実装し、エンドツーエンドで検証済みです：E2E 暗号化リバーストンネル、独立した静的 musl `veldeck-agent`、統合コントロールプレーン `veldeck-server`（SQLite WAL + SSH + Agent Hub + React 19 UI 埋込）、Git ロールバック付き宣言的 Docker Compose / Caddyfile ワークフロー、コントロールプレーン AI Ops Copilot、SQLite WAL オンラインバックアップ、systemd 連携 A/B 更新、および Tauri 2 デスクトップシェル。

### `veldeck-agent` 実測ベンチマーク（`x86_64-unknown-linux-musl`、Phase 1–3 全機能込み）

| 指標 | 目標 | 実測値（`v0.1.0`） |
| --- | --- | --- |
| 静的 musl バイナリサイズ | ~5 MB | **`2.21 MiB`**（`2,315,240 bytes`、`static-pie linked, stripped`） |
| 接続中アイドルメモリ（`VmRSS`） | 5–10 MB | **`1.94 MiB`**（`1,984 kB`、`RssAnon: 380 kB`、`Threads: 1`） |

## なぜ Veldeck なのか？

512 MB の VPS に 200 MB 以上を消費する管理パネルを常駐させるとワークロード用の余裕がほとんど残りません。ホストごとに個別パネルを置くと認証・更新・管理ポートも分散し、CGNAT 配下の自宅 NAS には公開できるグローバル IP すらありません。

Veldeck は外部データベース依存ゼロの単一コントロールプレーンへ管理を集約します：

- **ゼロインストール SSH モード**：到達可能なホストに常駐プロセスを追加しません。
- **超軽量エージェントモード**：NAT/プライベートホストから TCP 443 へ発信接続し、実測 **`2.21 MiB` 静的 musl バイナリ**・接続中アイドル RAM **`1.94 MiB`** を達成。
- **ファイルが唯一の真実源**：Veldeck やエージェントが停止しても Compose スタック、リバースプロキシ、systemd サービスはそれぞれのスーパーバイザー下で稼働し続けます。

## 実装済み機能

- **Linux Web サーバー＆Tauri 2 デスクトップコンソール。** React 19 UI を埋め込んだ単一バイナリまたは Docker コンテナ（`deploy/docker/`）として `veldeck-server` を配置でき、Tauri 2 アプリ（`apps/desktop/`）は **Local Mode**（起動ごとの 256-bit Bearer トークン付き `127.0.0.1:0` 内蔵エンジン）と **Remote Client Mode** に対応します。
- **プロキシ親和性の高い E2E 暗号化トンネル。** 外側は `25s` キープアライブ付きの標準片方向 HTTPS/WSS（`:443`）で Nginx・Caddy・Cloudflare Tunnel を安定通過。内部では長期 **Ed25519** 鍵に紐づけた **Noise XX（X25519）** 相互ハンドシェイクで E2EE を実現し、**Yamux** 多重化と **Protobuf（`prost`）** でバージョン互換 RPC を提供します。
- **ファイル優先の宣言的サービス管理。** ネイティブファイル（`compose.yaml`、`Caddyfile`）を**唯一の書き込み真実源**とし、`編集 -> リアルタイム Diff -> 構文検証（docker compose config / caddy validate） -> 楽観ロック付きアトミック書込＆Git コミット -> リロード/適用` およびワンクリック Git ロールバックを提供。Caddy Admin API（`127.0.0.1:2019`）は**読み取り専用 GET** に厳格限定します。
- **統合フリート管理・Web ターミナル・ファイルマネージャー。** SSH と Agent の両方でライブ `/proc` メトリクス、対話型 PTY（`xterm.js`）、SHA-256 楽観ロック付きファイル編集を同一 UI で操作可能。
- **コントロールプレーン AI Ops Copilot、オンラインバックアップ、A/B 更新。** Copilot は `veldeck-core` 内のみで実行（エージェント非搭載）：読み取り専用診断 -> Diff 提案 -> オペレーター承認後に適用。SQLite WAL オンラインスナップショット（`VACUUM INTO`）と SHA-256 検証付き A/B ステージング（`veldeck-agent stage-update` + [veldeck-agent-ab-switch.sh](../../deploy/systemd/veldeck-agent-ab-switch.sh)）を搭載。

## クイックスタート

```bash
# 1. Web UI をビルドし veldeck-server を起動
cd apps/web && npm ci && npm run build && cd ../..
VELDECK_BIND="0.0.0.0:8080" VELDECK_DATA_DIR="./data" VELDECK_PUBLIC_URL="http://localhost:8080" \
  cargo run --release -p veldeck-server

# または Docker Compose でデプロイ:
docker compose -f deploy/docker/compose.server.yaml up -d --build

# 2. 静的 musl 版 veldeck-agent をビルド:
cargo build --release --target x86_64-unknown-linux-musl -p veldeck-agent
```

## アーキテクチャ概要

~~~text
 Tauri 2 デスクトップ (Local / Remote)      Linux Web サーバー (単一バイナリ / Docker)
 Windows / macOS / Linux                    HTTPS ブラウザ (直接 / Nginx / CF Tunnel)
             |                                               |
             +------------------ 共通 Web UI -----------------+
                                    |
                              Rust コアエンジン
                                    |
                              NodeTransport
                          /                   \
                 russh による SSH         リバーストンネル待受
                       |                  ^  WSS :443 -> Noise XX/Ed25519 -> Yamux -> Protobuf
                       v                  |  エージェントからアウトバウンド発信
                   SSH ホスト           NAT / プライベート Linux 上の veldeck-agent
~~~

`NodeTransport` が PTY・ファイル・コマンド実行・Compose/Caddy ワークフロー・メトリクスを統一抽象化します。

## エージェント設計とセキュリティモデル

**`veldeck-agent` は `veldeck-server` と完全に分離してビルド・配布**されます（SQLite・Axum・Web UI 依存ゼロ）。

| 特性 | 実装された挙動 |
| --- | --- |
| `2.21 MiB` バイナリ | 独立した静的リンク Linux `musl` バイナリ（`opt-level="z"`、LTO、strip）。 |
| アイドル時 `1.94 MiB` RAM | シングルスレッド Tokio、直接 `/proc` 解析（`sysinfo` 不使用）、`nix` PTY、オンデマンドストリーム。 |
| 定常時ディスク書込ゼロ | 購読中のみメモリ内でメトリクスをサンプリング。 |
| インバウンド待受ポートゼロ | TCP 443 のアウトバウンド WSS のみ（`25s` WS キープアライブ）。 |

### ローカル強制の権限モード

- **`observer`**：読み取り専用テレメトリおよびサービス状態監視（シェル・書込・変更不可）。
- **`container`**：ポリシー制限付きコンテナ管理（ローカル許可ディレクトリ内の Compose 操作・ログ・確認）。生の `/var/run/docker.sock` 転送は**一切禁止**し、静的ポリシー検証により `privileged: true`、`pid: host`、`network_mode: host` および機密ホストマウントを遮断します。
- **`full`**：対話型 PTY、ファイル転送、ネイティブ設定編集、特権ランタイムアクセスを含む完全管理。

### サプライチェーン信頼とゼロテレメトリ

- **ゼロテレメトリ**：`veldeck-server` / `veldeck-agent` ともに外部送信・利用統計収集を行いません。
- **検証可能なリリース**：[release.yml](../../.github/workflows/release.yml) が `v*`・`agent-v*`・`server-v*` タグ向けに `SHA256SUMS` と GitHub Artifact Attestations（SLSA provenance）を生成します。詳細は [SECURITY.md](../../SECURITY.md)。

## ネットワーク構成と NAT の境界

| トポロジ | 接続方法 |
| --- | --- |
| **公開コントロールプレーン + NAT ノード** | 到達可能な VPS に `veldeck-server` を配置し、NAT エージェントから WSS :443 で発信接続。 |
| **プライベート LAN / Overlay VPN（Tailscale、ZeroTier）** | 私設ネットワーク内でデスクトップまたはローカルサーバーを実行し、プライベート IP で SSH / Agent 接続。 |
| **完全プライベートなコントロールプレーン + 遠隔 NAT ノード** | **Cloudflare Tunnel** または `frp` で公開。アプリ層の Noise/Ed25519 E2EE によりエッジプロキシは中身を復号不可。 |

## リポジトリ構成

~~~text
veldeck/
├── Cargo.toml              # Rust workspace ルート（Server / Agent 独立ビルド）
├── crates/
│   ├── veldeck-proto/      # Protobuf (.proto) スキーマと共有型
│   ├── veldeck-wire/       # Noise XX + Ed25519 署名結合 + Yamux + WS（DB/Web 非依存）
│   ├── veldeck-core/       # NodeTransport、russh、SQLite WAL、暗号化認証情報、AI Copilot
│   ├── veldeck-server/     # Axum Web コントロールプレーン（apps/web 埋込）
│   └── veldeck-agent/      # 2.21 MiB 静的 musl Linux エージェント（proto + wire のみ依存）
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Tauri 2 シェル（Local Mode で 127.0.0.1:0 Axum を内蔵）
├── deploy/
│   ├── docker/             # Dockerfile.server および compose.server.yaml
│   └── systemd/            # veldeck-agent.service および A/B ロールバックスクリプト
└── docs/                   # RFC および 9 言語の README
~~~

## ロードマップ

| Phase | スコープ | 状態 |
| --- | --- | --- |
| 1 | ワイヤープロトコル（`veldeck-proto` + `veldeck-wire`）、独立 `veldeck-agent`＆`veldeck-server`、SSH/Agent トランスポート、対話型 PTY、ファイル転送、オンデマンドメトリクス、実測ベンチマーク。 | **実装済み** |
| 2 | 宣言的 Docker Compose＆Caddyfile ワークフロー（編集・Diff・構文検証・楽観ロック原子書込・Git 履歴/ロールバック）と読み取り専用ランタイム監視。 | **実装済み** |
| 3 | Tauri 2 デスクトップアプリ（Local/Remote）、AI Ops Copilot、SQLite WAL オンラインバックアップ、Docker/systemd 配備、SLSA リリース、supervisor 連携 A/B 更新。 | **実装済み** |

## ライセンス

[Apache License 2.0](../../LICENSE)
