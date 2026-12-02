# Veldeck

[English](../../README.md) | [简体中文](README.zh-CN.md) | [Español](README.es.md) | [日本語](README.ja.md) | [Deutsch](README.de.md) | [Français](README.fr.md) | [Português](README.pt.md) | [Русский](README.ru.md) | [한국어](README.ko.md) | **हिन्दी**

Veldeck क्लाउड नेटवर्क, होम लैब और प्राइवेट सबनेट में Linux होस्ट्स को मैनेज करने के लिए एक अल्ट्रा-लाइटवेट Rust कंट्रोल प्लेन और रिवर्स-टनल एजेंट है। इसे Linux वेब सर्वर या Tauri 2 डेस्कटॉप ऐप के रूप में चलाएँ। प्रत्येक होस्ट मौजूदा SSH (बिना इंस्टॉलेशन) या स्वतंत्र `<10 MB` स्टैटिक Linux एजेंट के ज़रिए जुड़ता है।

**स्थिति — Phase 1, 2 और 3 पूर्णतः लागू एवं सत्यापित (`v0.1.0`)।** [RFC-0001](../rfcs/RFC-0001-architecture.md) का संपूर्ण आर्किटेक्चर लागू और एंड-टू-एंड सत्यापित है: एन्क्रिप्टेड रिवर्स-टनल प्रोटोकॉल, स्वतंत्र स्टैटिक musl `veldeck-agent`, एकीकृत `veldeck-server` (SQLite WAL + SSH + Agent Hub + एम्बेडेड React 19 UI), Git रोलबैक सहित डिक्लेरेटिव Docker Compose व Caddyfile वर्कफ़्लो, कंट्रोल-प्लेन AI Ops Copilot, SQLite WAL ऑनलाइन बैकअप, systemd-समर्थित A/B अपडेट और Tauri 2 डेस्कटॉप शेल।

### `veldeck-agent` के वास्तविक बेंचमार्क (`x86_64-unknown-linux-musl`, Phases 1–3)

| मापदंड | लक्ष्य | वास्तविक माप (`v0.1.0`) |
| --- | --- | --- |
| स्टैटिक musl बाइनरी आकार | ~5 MB | **`2.21 MiB`** (`2,315,240 bytes`, `static-pie linked, stripped`) |
| कनेक्टेड आइडल मेमोरी (`VmRSS`) | 5–10 MB | **`1.94 MiB`** (`1,984 kB`, `RssAnon: 380 kB`, `Threads: 1`) |

## Veldeck क्यों?

512 MB VPS पर 200 MB+ RAM लेने वाला पैनल वास्तविक वर्कलोड के लिए बहुत कम जगह छोड़ता है। हर सर्वर पर अलग पैनल लगाने से लॉगिन, अपडेट और पोर्ट सुरक्षा बिखर जाती है, जबकि CGNAT के पीछे मौजूद होम NAS के पास पब्लिक IP भी नहीं होता।

Veldeck बिना किसी बाहरी डेटाबेस निर्भरता के प्रबंधन को एक स्थान पर लाता है:

- **ज़ीरो-इंस्टॉल SSH मोड**: सीधे पहुँच योग्य होस्ट्स पर कोई रेजिडेंट प्रोसेस नहीं जोड़ता।
- **अल्ट्रा-लाइटवेट एजेंट मोड**: NAT/प्राइवेट होस्ट्स से TCP 443 पर आउटबाउंड कनेक्ट होता है — केवल **`2.21 MiB` स्टैटिक musl बाइनरी** और **`1.94 MiB` कनेक्टेड आइडल RAM**।
- **फ़ाइलें ही सत्य का स्रोत हैं**: Veldeck या एजेंट बंद होने पर भी Compose स्टैक, रिवर्स प्रॉक्सी और systemd सेवाएँ अपने सुपरवाइज़र के अंतर्गत चलती रहती हैं।

## लागू की गई प्रमुख विशेषताएँ

- **Linux वेब सर्वर और Tauri 2 डेस्कटॉप कंसोल।** `veldeck-server` को सिंगल Linux बाइनरी (एम्बेडेड React 19 UI सहित) या Docker कंटेनर (`deploy/docker/`) के रूप में डिप्लॉय करें, या Tauri 2 ऐप (`apps/desktop/`) को **Local Mode** (प्रति-लॉन्च 256-bit Bearer टोकन वाला एम्बेडेड `127.0.0.1:0` इंजन) या **Remote Client Mode** में चलाएँ।
- **प्रॉक्सी-अनुकूल एंड-टू-एंड एन्क्रिप्टेड एजेंट टनल।** एजेंट `25s` कीपअलाइव के साथ मानक वन-वे HTTPS/WSS (`:443`) पर आउटबाउंड जुड़ते हैं और Nginx, Caddy व Cloudflare Tunnel को आसानी से पार करते हैं। भीतर **Ed25519** पहचान कुंजियों से बंधा **Noise XX (X25519)** हैंडशेक, **Yamux** और **Protobuf (`prost`)** चलते हैं।
- **फ़ाइल-प्रथम, डिक्लेरेटिव सेवा प्रबंधन।** नेटिव फ़ाइलें (`compose.yaml`, `Caddyfile`) ही **एकमात्र राइट सोर्स ऑफ़ ट्रुथ** हैं: संपादन -> लाइव Diff -> ड्राई-रन सत्यापन (`docker compose config` / `caddy validate`) -> ऑप्टिमिस्टिक-लॉक एटॉमिक राइट व Git कमिट -> रीलोड, साथ ही वन-क्लिक Git रोलबैक। Caddy Admin API (`127.0.0.1:2019`) केवल **रीड-ओनली GET** है।
- **एकीकृत फ़्लीट ओवरव्यू, वेब टर्मिनल और फ़ाइल मैनेजर।** SSH और Agent दोनों पर लाइव `/proc` मेट्रिक्स, इंटरैक्टिव PTY (`xterm.js`) और SHA-256 ऑप्टिमिस्टिक-लॉक फ़ाइल संपादन।
- **AI Ops Copilot, ऑनलाइन बैकअप और A/B अपडेट।** Copilot केवल `veldeck-core` में चलता है (एजेंट में कभी नहीं): रीड-ओनली डायग्नोस्टिक्स -> Diff प्रस्ताव -> ऑपरेटर स्वीकृति। इसमें SQLite WAL ऑनलाइन स्नैपशॉट (`VACUUM INTO`) और SHA-256 सत्यापित A/B स्टेजिंग (`veldeck-agent stage-update` + [veldeck-agent-ab-switch.sh](../../deploy/systemd/veldeck-agent-ab-switch.sh)) शामिल हैं।

## त्वरित शुरुआत

```bash
# 1. वेब UI बिल्ड करें और veldeck-server चलाएँ
cd apps/web && npm ci && npm run build && cd ../..
VELDECK_BIND="0.0.0.0:8080" VELDECK_DATA_DIR="./data" VELDECK_PUBLIC_URL="http://localhost:8080" \
  cargo run --release -p veldeck-server

# या Docker Compose से डिप्लॉय करें:
docker compose -f deploy/docker/compose.server.yaml up -d --build

# 2. स्टैटिक musl veldeck-agent बिल्ड करें:
cargo build --release --target x86_64-unknown-linux-musl -p veldeck-agent
```

## आर्किटेक्चर अवलोकन

~~~text
 Tauri 2 डेस्कटॉप ऐप (Local / Remote)       Linux वेब सर्वर (सिंगल बाइनरी / Docker)
 Windows / macOS / Linux                    HTTPS ब्राउज़र (सीधा / Nginx / CF Tunnel)
             |                                               |
             +------------------ साझा Web UI -----------------+
                                    |
                              Rust कोर इंजन
                                    |
                              NodeTransport
                          /                   \
                 russh द्वारा SSH        रिवर्स-टनल लिसनर
                       |                  ^  WSS :443 -> Noise XX/Ed25519 -> Yamux -> Protobuf
                       v                  |  एजेंट द्वारा आउटबाउंड शुरू
                   SSH होस्ट            NAT / प्राइवेट Linux होस्ट पर veldeck-agent
~~~

## एजेंट सुरक्षा मॉडल

**`veldeck-agent` को `veldeck-server` से पूरी तरह स्वतंत्र रूप से बिल्ड और पैकेज किया जाता है** (शून्य SQLite, शून्य Axum, शून्य UI डिपेंडेंसी)।

| गुण | लागू व्यवहार |
| --- | --- |
| `2.21 MiB` बाइनरी | स्वतंत्र स्टैटिक Linux `musl` बाइनरी (`opt-level="z"`, LTO, stripped)। |
| आइडल स्थिति में `1.94 MiB` RAM | सिंगल-थ्रेडेड Tokio, सीधा `/proc` पार्सर (`sysinfo` नहीं), `nix` PTY और ऑन-डिमांड स्ट्रीम्स। |
| स्थिर अवस्था में शून्य डिस्क राइट | केवल सब्सक्राइबर होने पर मेमोरी में मेट्रिक्स सैंपलिंग। |
| शून्य इनबाउंड लिसनिंग पोर्ट्स | केवल TCP 443 पर आउटबाउंड WSS (`25s` WS कीपअलाइव)। |

### स्थानीय रूप से लागू क्षमता मोड

- **`observer`**: रीड-ओनली टेलीमेट्री और सेवा स्थिति (कोई शेल, फ़ाइल राइट या बदलाव नहीं)।
- **`container`**: पॉलिसी-सीमित कंटेनर प्रबंधन (स्थानीय रूप से अनुमत निर्देशिकाओं में Compose संचालन)। रॉ `/var/run/docker.sock` फ़ॉरवर्डिंग **कभी अनुमत नहीं** है; स्टैटिक पॉलिसी जाँच `privileged: true`, `pid: host`, `network_mode: host` और संवेदनशील होस्ट माउंट्स को ब्लॉक करती है।
- **`full`**: पूर्ण होस्ट प्रशासन, जिसमें इंटरैक्टिव PTY, फ़ाइल ट्रांसफ़र, नेटिव कॉन्फ़िग संपादन और विशेषाधिकार प्राप्त रनटाइम एक्सेस शामिल है।

### सप्लाई-चेन विश्वास और शून्य टेलीमेट्री

- **शून्य टेलीमेट्री**: न `veldeck-server` और न ही `veldeck-agent` कोई एनालिटिक्स भेजता है।
- **सत्यापन योग्य रिलीज़**: [release.yml](../../.github/workflows/release.yml) टैग `v*`, `agent-v*` और `server-v*` के लिए `SHA256SUMS` व GitHub Artifact Attestations (SLSA provenance) प्रकाशित करता है। देखें [SECURITY.md](../../SECURITY.md)।

## नेटवर्क टोपोलॉजी और NAT सीमा

| टोपोलॉजी | कनेक्शन का तरीका |
| --- | --- |
| **पब्लिक कंट्रोल प्लेन + NAT नोड्स** | किसी भी पहुँच योग्य VPS पर `veldeck-server` चलाएँ; NAT एजेंट WSS :443 पर आउटबाउंड जुड़ते हैं। |
| **प्राइवेट LAN / Overlay VPN (Tailscale, ZeroTier)** | प्राइवेट नेटवर्क में डेस्कटॉप या लोकल सर्वर चलाएँ; प्राइवेट IP पर SSH या एजेंट से जुड़ें। |
| **पूर्णतः प्राइवेट कंट्रोल प्लेन + दूरस्थ NAT नोड्स** | **Cloudflare Tunnel** या `frp` के ज़रिए उपलब्ध कराएँ। Noise/Ed25519 E2EE के कारण एज प्रॉक्सी ट्रैफ़िक नहीं पढ़ सकते। |

## रिपॉजिटरी संरचना

~~~text
veldeck/
├── Cargo.toml              # Rust workspace रूट (स्वतंत्र server व agent बिल्ड)
├── crates/
│   ├── veldeck-proto/      # Protobuf (.proto) स्कीमा व साझा टाइप्स
│   ├── veldeck-wire/       # Noise XX + Ed25519 बाइंडिंग + Yamux + WS (बिना DB/web)
│   ├── veldeck-core/       # NodeTransport, russh, SQLite WAL, वॉल्ट, AI Copilot
│   ├── veldeck-server/     # Axum वेब कंट्रोल प्लेन (apps/web एम्बेडेड)
│   └── veldeck-agent/      # 2.21 MiB स्टैटिक musl Linux एजेंट (केवल proto + wire)
├── apps/
│   ├── web/                # React 19 + TypeScript + Vite + Tailwind CSS v4 + xterm.js
│   └── desktop/            # Tauri 2 शेल (Local Mode में 127.0.0.1:0 Axum एम्बेडेड)
├── deploy/
│   ├── docker/             # Dockerfile.server और compose.server.yaml
│   └── systemd/            # veldeck-agent.service और A/B रोलबैक स्क्रिप्ट
└── docs/                   # RFCs और 9 बहुभाषी READMEs
~~~

## रोडमैप

| Phase | कार्यक्षेत्र | स्थिति |
| --- | --- | --- |
| 1 | वायर प्रोटोकॉल (`veldeck-proto` + `veldeck-wire`), स्वतंत्र `veldeck-agent` व `veldeck-server`, SSH/Agent ट्रांसपोर्ट, इंटरैक्टिव PTY, फ़ाइल ट्रांसफ़र, ऑन-डिमांड मेट्रिक्स और वास्तविक बेंचमार्क। | **लागू** |
| 2 | डिक्लेरेटिव Docker Compose व Caddyfile वर्कफ़्लो (संपादन, Diff, ड्राई-रन सत्यापन, ऑप्टिमिस्टिक-लॉक एटॉमिक राइट, Git इतिहास/रोलबैक) तथा रीड-ओनली रनटाइम जाँच। | **लागू** |
| 3 | Tauri 2 डेस्कटॉप ऐप (Local व Remote), AI Ops Copilot, SQLite WAL ऑनलाइन बैकअप, Docker/systemd डिप्लॉयमेंट, SLSA रिलीज़ और A/B अपडेट्स। | **लागू** |

## लाइसेंस

[Apache License 2.0](../../LICENSE)
