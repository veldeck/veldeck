# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | [日本語](README.ja.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Português](README.pt.md) | **Русский** | [한국어](README.ko.md) | [हिन्दी](README.hi.md)

Veldeck — это сверхлёгкая плоскость управления (control plane) и агент с обратным туннелем на Rust для администрирования Linux-хостов в облаке, homelab и приватных подсетях. Запускайте консоль как Linux веб-сервер или десктопное приложение Tauri 2. Каждый хост подключается по существующему SSH (без установки) или через отдельный статический Linux-агент `<10 МБ`.

**Статус — Фазы 1, 2 и 3 полностью реализованы (`v0.1.0`).** Архитектура [RFC-0001](../rfcs/RFC-0001-architecture.md) реализована и проверена сквозными тестами: шифрованный протокол обратного туннеля, автономный статический musl `veldeck-agent`, единый `veldeck-server` (SQLite WAL + SSH + Agent Hub + встроенный React 19 UI), декларативные сценарии Docker Compose и Caddyfile с Git-откатом, AI Ops Copilot в плоскости управления, горячие бэкапы SQLite WAL, A/B-обновления под управлением systemd и оболочка Tauri 2.

### Измеренные бенчмарки `veldeck-agent` (`x86_64-unknown-linux-musl`, Фазы 1–3)

| Метрика | Цель | Измерено (`v0.1.0`) |
| --- | --- | --- |
| Размер статического musl-бинарника | ~5 МБ | **`2.21 MiB`** (`2,315,240 bytes`, `static-pie linked, stripped`) |
| ОЗУ в простое с подключением (`VmRSS`) | 5–10 МБ | **`1.94 MiB`** (`1,984 kB`, `RssAnon: 380 kB`, `Threads: 1`) |

## Зачем нужен Veldeck?

На VPS с 512 МБ ОЗУ постоянная панель, потребляющая 200+ МБ, почти не оставляет памяти самим сервисам. Отдельная панель на каждом сервере дробит входы, обновления и открытые порты, а домашний NAS за CGNAT вообще не имеет публичного IP.

Veldeck объединяет управление в одной плоскости без внешних баз данных:

- **Режим SSH без установки**: никаких фоновых процессов на доступных хостах.
- **Сверхлёгкий режим агента**: исходящее подключение TCP 443 с NAT/приватных хостов в **статическом musl-бинарнике `2.21 MiB`** и **`1.94 MiB` ОЗУ в простое**.
- **Файлы остаются источником истины**: стеки Compose, обратные прокси и systemd-сервисы продолжают работать даже при остановке Veldeck или агента.

## Реализованные возможности

- **Linux веб-сервер и десктоп Tauri 2.** Разворачивайте `veldeck-server` как единый Linux-бинарник (со встроенным React 19 UI) или Docker-контейнер (`deploy/docker/`) либо запускайте Tauri 2 (`apps/desktop/`) в **Local Mode** (встроенный движок `127.0.0.1:0` с 256-битным Bearer-токеном на запуск) или **Remote Client Mode**.
- **Сквозной шифрованный туннель, совместимый с прокси.** Агент выходит наружу по стандартному одностороннему HTTPS/WSS (`:443`) с keepalive `25s` через Nginx, Caddy и Cloudflare Tunnel. Внутри WebSocket взаимное рукопожатие **Noise XX (X25519)** с привязкой к **Ed25519** обеспечивает E2EE, **Yamux** мультиплексирует потоки, а **Protobuf (`prost`)** гарантирует совместимость версий.
- **Декларативное файловое управление сервисами.** Нативные файлы (`compose.yaml`, `Caddyfile`) — **единственный источник истины для записи**: правка -> живой diff -> проверка (`docker compose config` / `caddy validate`) -> атомарная запись с оптимистичной блокировкой и Git-коммит -> reload, плюс откат по истории Git в один клик. Caddy Admin API (`127.0.0.1:2019`) строго **только GET на чтение**.
- **Единый обзор флота, веб-терминал и файловый менеджер.** Живые метрики `/proc`, интерактивный PTY (`xterm.js`) и редактирование/передача файлов с оптимистичной блокировкой SHA-256 для SSH- и Agent-узлов.
- **AI Ops Copilot, онлайн-бэкапы и A/B-обновления.** Copilot работает строго в `veldeck-core` (никогда в агенте): read-only диагностика -> предложение diff -> подтверждение оператора. Включены горячие снимки SQLite WAL (`VACUUM INTO`) и A/B-обновления с проверкой SHA-256 (`veldeck-agent stage-update` + [veldeck-agent-ab-switch.sh](../../deploy/systemd/veldeck-agent-ab-switch.sh)).

## Быстрый старт

```bash
# 1. Собрать Web UI и запустить veldeck-server
cd apps/web && npm ci && npm run build && cd ../..
VELDECK_BIND="0.0.0.0:8080" VELDECK_DATA_DIR="./data" VELDECK_PUBLIC_URL="http://localhost:8080" \
  cargo run --release -p veldeck-server

# Или развернуть через Docker Compose:
docker compose -f deploy/docker/compose.server.yaml up -d --build

# 2. Собрать статический musl veldeck-agent:
cargo build --release --target x86_64-unknown-linux-musl -p veldeck-agent
```

## Обзор архитектуры

~~~text
 Десктоп Tauri 2 (Local / Remote)          Linux веб-сервер (один бинарник / Docker)
 Windows / macOS / Linux                   Браузер HTTPS (прямо / Nginx / CF Tunnel)
             |                                               |
             +----------------- Общий Web UI ----------------+
                                    |
                               Ядро на Rust
                                    |
                              NodeTransport
                          /                   \
                 SSH через russh         Слушатель обратных туннелей
                       |                  ^  WSS :443 -> Noise XX/Ed25519 -> Yamux -> Protobuf
                       v                  |  инициируется агентом наружу
                   SSH-хост             veldeck-agent на NAT / приватном Linux-хосте
~~~

## Модель безопасности агента

**`veldeck-agent` собирается и распространяется полностью независимо** от `veldeck-server` (ноль SQLite, ноль Axum, ноль UI-зависимостей).

| Свойство | Реализованное поведение |
| --- | --- |
| Бинарник `2.21 MiB` | Отдельный статический Linux `musl`-файл (`opt-level="z"`, LTO, stripped). |
| `1.94 MiB` ОЗУ в простое | Однопоточный Tokio, прямое чтение `/proc` (без `sysinfo`), PTY на `nix` и потоки по запросу. |
| Ноль фоновой записи на диск | Метрики собираются в памяти только при наличии подписчика. |
| Ноль открытых входящих портов | Только исходящий WSS на TCP 443 с `25s` WS keepalive. |

### Локально принуждаемые режимы прав

- **`observer`**: телеметрия и статус сервисов только для чтения (без shell, записи и изменений).
- **`container`**: управление контейнерами по политикам (Compose в локально разрешённых каталогах). Сырой проброс `/var/run/docker.sock` **категорически запрещён**; статическая проверка блокирует `privileged: true`, `pid: host`, `network_mode: host` и чувствительные bind-монтирования.
- **`full`**: полное администрирование хоста, включая PTY, файлы, правку конфигов и привилегированный доступ к runtime.

### Доверие цепочке поставок и ноль телеметрии

- **Ноль телеметрии**: ни `veldeck-server`, ни `veldeck-agent` не отправляют аналитику.
- **Проверяемые сборки**: [release.yml](../../.github/workflows/release.yml) публикует `SHA256SUMS` и GitHub Artifact Attestations (SLSA provenance) для тегов `v*`, `agent-v*` и `server-v*`. См. [SECURITY.md](../../SECURITY.md).

## Сетевая топология и границы NAT

| Топология | Как работает подключение |
| --- | --- |
| **Публичный control plane + NAT-узлы** | Разверните `veldeck-server` на доступном VPS; NAT-агенты подключаются по WSS :443. |
| **Приватная LAN / Overlay VPN (Tailscale, ZeroTier)** | Запустите десктоп или локальный сервер в приватной сети; подключайтесь по приватным IP через SSH или агент. |
| **Полностью приватный control plane + удалённые NAT-узлы** | Опубликуйте control plane через **Cloudflare Tunnel** или `frp`. Прикладное E2EE (Noise/Ed25519) не позволяет прокси читать трафик. |

## Структура репозитория

~~~text
veldeck/
├── Cargo.toml              # Корень Rust workspace (независимые сборки server и agent)
├── crates/
│   ├── veldeck-proto/      # Схемы Protobuf (.proto) и общие типы
│   ├── veldeck-wire/       # Noise XX + привязка Ed25519 + Yamux + WS (без DB/web)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, хранилище, AI Copilot
│   ├── veldeck-server/     # Плоскость управления Axum (встраивает apps/web)
│   └── veldeck-agent/      # Статический musl-агент 2.21 MiB (только proto + wire)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Оболочка Tauri 2 (Local Mode встраивает Axum 127.0.0.1:0)
├── deploy/
│   ├── docker/             # Dockerfile.server и compose.server.yaml
│   └── systemd/            # veldeck-agent.service и скрипт A/B-отката
└── docs/                   # RFC и 9 переведённых README
~~~

## Дорожная карта

| Фаза | Объём | Статус |
| --- | --- | --- |
| 1 | Протокол (`veldeck-proto` + `veldeck-wire`), независимые `veldeck-agent` и `veldeck-server`, SSH/Agent транспорты, PTY, файлы, метрики по запросу и реальные бенчмарки. | **Реализовано** |
| 2 | Декларативные сценарии Docker Compose и Caddyfile (правка, diff, dry-run валидация, атомарная запись с оптимистичной блокировкой, Git-история/откат) и read-only мониторинг. | **Реализовано** |
| 3 | Десктоп Tauri 2 (Local и Remote), AI Ops Copilot, горячие бэкапы SQLite WAL, деплой Docker/systemd, SLSA-релизы и A/B-обновления. | **Реализовано** |

## Лицензия

[Apache License 2.0](../../LICENSE)
