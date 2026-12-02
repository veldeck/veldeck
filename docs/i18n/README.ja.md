# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | **日本語** | [Deutsch](README.de.md) | [Français](README.fr.md) | [Português](README.pt.md) | [Русский](README.ru.md) | [한국어](README.ko.md) | [हिन्दी](README.hi.md)

Veldeck は、クラウドネットワーク、ホームラボ、プライベートサブネット上の Linux ホストを管理するための超軽量 Rust 製コントロールプレーン＆リバーストンネルエージェントです。Linux Web サーバーまたは Tauri 2 デスクトップアプリとして動作し、各ホストは既存 SSH（ゼロインストール）または独立した `<10 MB` の静的 Linux エージェント経由で接続します。

**ステータス — 初期開発 / RFC 段階。** 本リポジトリには確定済みのアーキテクチャ仕様（[RFC-0001](../rfcs/RFC-0001-architecture.md)）とロードマップを収録しています。リソース数値は Phase 1 完了後にベンチマーク検証する設計目標です。

## なぜ Veldeck なのか？

512 MB の VPS に 200 MB 以上を消費する管理パネルを常駐させるとワークロード用の余裕がほとんど残りません。ホストごとに個別パネルを置くと認証・更新・管理ポートも分散し、CGNAT 配下の自宅 NAS には公開できるグローバル IP すらありません。

Veldeck は外部データベース依存ゼロの単一コントロールプレーンへ管理を集約します：

- **ゼロインストール SSH モード**：到達可能なホストに常駐プロセスを追加しません。
- **超軽量エージェントモード**：NAT/プライベートホストから TCP 443 へ発信接続し、**約 5 MB の静的 musl バイナリ**と **アイドル時 5–10 MB RAM** を目指します。
- **ファイルが唯一の真実源**：Veldeck やエージェントが停止しても Compose スタック、リバースプロキシ、systemd サービスはそれぞれのスーパーバイザー下で稼働し続けます。

## 設計中の主な機能

- **Linux Web サーバー＆Tauri 2 デスクトップコンソール。** Web UI を埋め込んだ単一バイナリまたは Docker コンテナとして `veldeck-server` を配置でき、Windows / macOS / Linux 向け Tauri 2 アプリでは **Local Mode**（組み込みエンジンで SSH および LAN/VPN ホストを直接管理）と **Remote Client Mode**（到達可能な `veldeck-server` に接続）を切り替えられます。
- **プロキシ親和性の高い E2E 暗号化トンネル。** 外側は `<30s` キープアライブ付きの標準片方向 HTTPS/WSS（`:443`）で Nginx・Caddy・Cloudflare Tunnel を安定通過。内部では長期 **Ed25519** 鍵に紐づけた **Noise XX（X25519）** 相互ハンドシェイクでエンドツーエンド暗号化を行い、**Yamux** による多重化と **Protobuf（`prost`）** によるバージョン互換 RPC を提供します。
- **ファイル優先の宣言的サービス管理。** ネイティブファイル（`compose.yaml`、`Caddyfile` / Nginx 設定、`systemd` ユニット）を**唯一の書き込み真実源**とし、`編集 -> Diff プレビュー -> 構文検証（caddy validate / docker compose config） -> 楽観ロック付きアトミック書込＆Git コミット -> リロード` で安全に適用。Caddy Admin API 等は**読み取り専用監視**に限定します。
- **統合フリート管理・Web ターミナル・ファイルマネージャー。** SSH と Agent の両方でライブメトリクス、対話型 PTY（`xterm.js`）、ファイル転送を同一 UI で操作できます。
- **AI Ops Copilot（Phase 3）。** コントロールプレーン側のみで動作（エージェントには不搭載）。読み取り専用診断から変更案・Diff を提示し、オペレーター承認後にローカル権限内で適用します。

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

`NodeTransport` が PTY・ファイル・コマンド実行・メトリクスを統一抽象化します。SSH モードでの常駐エージェント不在や制限付き `sshd` でのソケット転送不可といった差分は、ホスト側インストールを求めず優雅にフォールバックします（SSH exec によるオンデマンド `/proc` 取得など）。

## エージェント設計目標とセキュリティモデル

プロトコルの原子的な変更とリリース整合のためモノレポで開発しますが、**`veldeck-agent` は `veldeck-server` と完全に分離してビルド・配布**されます（SQLite・Axum・Web UI 依存ゼロ）。

| 目標 | 想定される挙動 |
| --- | --- |
| 約 5 MB バイナリ | 独立した静的リンク Linux `musl` バイナリ（`opt-level="z"`、LTO、strip）。 |
| アイドル時 5–10 MB RAM | 制限された非同期ワーカー、直接 `/proc` 解析（`sysinfo` 不使用）、`nix` PTY、オンデマンドストリーム。 |
| 定常時ディスク書込ゼロ | 購読中のみメモリ内でメトリクスをサンプリング。 |
| インバウンド待受ポートゼロ | TCP 443 のアウトバウンド WSS のみ（`25s` WS キープアライブ）。 |

### ローカル強制の権限モード

各エージェントホストがローカルで 1 つのモードを固定し、リモート側からの権限昇格は不可能です：

- **`observer`**：読み取り専用テレメトリおよびサービス状態監視（シェル・書込・変更不可）。
- **`container`**：ポリシー制限付きコンテナ管理（ローカル許可ディレクトリ内の Compose 操作・ログ・確認）。生の `/var/run/docker.sock` 転送は root 等価のため**一切禁止**し、隔離された Rootless ランタイムを明示利用する場合を除き `--privileged` や機密ホストマウントを遮断します。
- **`full`**：対話型 PTY、ファイル転送、ネイティブ設定編集、特権ランタイムアクセスを含む完全管理（ホスト Docker デーモンへのアクセスは root 等価と明示）。

### サプライチェーン信頼とゼロテレメトリ

- **ゼロテレメトリ**：`veldeck-server` / `veldeck-agent` ともに一切の外部送信・利用統計収集を行いません。
- **検証可能なリリース**：公式ビルドには `SHA256SUMS` と GitHub Artifact Attestations（SLSA provenance）および GHCR イメージを付与予定。詳細は [SECURITY.md](../../SECURITY.md)。

## ネットワーク構成と NAT の境界

Veldeck はアウトバウンド WSS :443 によって**片側 NAT**を解決し、約 5 MB の軽量さと TCP 443 の確実性を守るため P2P UDP ホールパンチングや公開リレー基盤は組み込みません。

| トポロジ | 接続方法 |
| --- | --- |
| **公開コントロールプレーン + NAT ノード** | 到達可能な VPS に `veldeck-server` を配置し、NAT エージェントから WSS :443 で発信接続。 |
| **プライベート LAN / Overlay VPN（Tailscale、ZeroTier）** | 私設ネットワーク内でデスクトップまたはローカルサーバーを実行し、プライベート IP で SSH / Agent 接続。 |
| **完全プライベートなコントロールプレーン + 遠隔 NAT ノード** | **Cloudflare Tunnel** または `frp` で公開。アプリ層の Noise/Ed25519 E2EE によりエッジプロキシは中身を復号不可。 |

## リポジトリ構成と技術スタック

~~~text
veldeck/
├── Cargo.toml              # Rust workspace ルート（Server / Agent 独立ビルド）
├── crates/
│   ├── veldeck-proto/      # Protobuf (.proto) スキーマと共有型
│   ├── veldeck-wire/       # Noise XX + Ed25519 署名結合 + Yamux（DB/Web 非依存）
│   ├── veldeck-core/       # NodeTransport、russh、SQLite WAL、暗号化認証情報
│   ├── veldeck-server/     # Axum Web コントロールプレーン（apps/web 埋込）
│   └── veldeck-agent/      # 約 5 MB 静的 musl Linux エージェント（proto + wire のみ依存）
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Tauri 2 シェル（Local Mode で 127.0.0.1:0 Axum を内蔵）
└── docs/                   # RFC および多言語 README
~~~

| レイヤー | 予定スタック |
| --- | --- |
| ワイヤープロトコル | 標準 WSS `:443` + `snow`（`Noise_XX_25519_ChaChaPoly_BLAKE2s`）+ `ed25519-dalek` + `yamux` + `prost`（Protobuf） |
| コントロールプレーン | Rust、Axum、`sqlx`（同梱 SQLite WAL）、`russh` + `russh-sftp` + `russh-config`、Argon2id + XChaCha20-Poly1305 |
| エージェント | Rust（`musl`）、最小 Tokio、`rustls`（`ring`）、`nix` PTY、直接 `/proc` パーサー |
| デスクトップ＆UI | Tauri 2、React 19、TypeScript、Vite、Tailwind CSS v4、`@xterm/xterm`、CodeMirror 6 |

## ロードマップ

| Phase | 予定スコープ |
| --- | --- |
| 1 | ワイヤープロトコル（`veldeck-proto` + `veldeck-wire`）、独立 `veldeck-agent`＆`veldeck-server`、SSH/Agent トランスポート、対話型 PTY、ファイル転送、オンデマンドメトリクス、実測ベンチマーク。 |
| 2 | 宣言的 Docker Compose＆Caddyfile ワークフロー（編集・Diff・構文検証・楽観ロック原子書込・Git 履歴/ロールバック）と読み取り専用ランタイム監視。 |
| 3 | Tauri 2 デスクトップアプリ（Local/Remote）、AI Ops Copilot、バックアップ、supervisor 連携 A/B 更新。 |

## ライセンス

[Apache License 2.0](../../LICENSE)
