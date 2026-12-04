<div align="center">

# Nens & Nens Companion

**A native Rust + Direct2D Dynamic Island & productivity hub for Windows 10/11, paired with a pure-OLED Kotlin Companion for Android 10+.**

[![Release](https://img.shields.io/badge/Release-Alpha%20v0.67-38BDF8?style=for-the-badge)](../../releases/tag/v0.67-alpha)
[![Windows](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D6?style=for-the-badge&logo=windows)](../../releases/tag/v0.67-alpha)
[![Android](https://img.shields.io/badge/Android-10%2B-34D399?style=for-the-badge&logo=android)](../../releases/tag/v0.67-alpha)
[![Rust](https://img.shields.io/badge/Desktop-Rust%20%2B%20Direct2D-F97316?style=for-the-badge&logo=rust)](#build-from-source)
[![Kotlin](https://img.shields.io/badge/Companion-Native%20Kotlin-A855F7?style=for-the-badge&logo=kotlin)](#build-from-source)
[![License: MIT](https://img.shields.io/badge/License-MIT-94A3B8?style=for-the-badge)](LICENSE)

</div>

---

**Nens** brings tactile, GPU-accelerated DirectComposition spring physics to the top edge of your Windows desktop — combining live media controls, synced lyrics, WASAPI audio visualization, a drag-and-drop shelf with horizontal clipboard history, Lightshot-style screen annotation, Pomodoro focus soundscapes, AI workflows, and real-time continuity with your Android phone over local Wi-Fi, Cloudflare Tunnel, or Tailscale.

> **Status:** `v0.67-alpha` (Pre-release). Expect rapid polish and please report issues via GitHub Issues.

---

## Showcase

<div align="center">

| Media, Synced Lyrics & Ambient Glow | Horizontal Side Dynamic Islands (Focus Left · Record Right) |
| :---: | :---: |
| ![Nens Media & Synced Lyrics](docs/media/notch-media-lyrics.png) | ![Nens Horizontal Side Dynamic Islands](docs/media/notch-focus-islands.png) |

| Smart Shelf & Horizontal Clipboard History | Ask AI & Live Screen Share |
| :---: | :---: |
| ![Nens Shelf & Clipboard](docs/media/notch-shelf-clipboard.png) | ![Nens Ask AI & Live](docs/media/notch-ai-live.png) |

| Studio Recorder & Focus Pomodoro | Android OLED Companion (Trackpad + Live Screen + Shortcuts) |
| :---: | :---: |
| ![Nens Recorder & Focus](docs/media/notch-recorder-focus.png) | ![Nens Companion Android](docs/media/android-companion.png) |

</div>

---

## Key Features

### Windows Desktop (`Nens.exe`)
- **Dynamic Notch & Horizontal Side Dynamic Islands**: Pure `#000000` OLED surface with hardware-accelerated Direct2D / DirectComposition spring physics, localized magnetic edge pull, click-through outside unstretched borders, true per-digit rolling odometer numerals, and lockstep auto-hide in fullscreen.
  - Active **Media** always holds top priority on the closed main Notch.
  - **Focus Timer** (`Left` side) and **Screen Recording** (`Right` side) float horizontally on the exact same Y center-line as the closed Notch, hover-expanding to reveal Pause/Resume & Stop controls.
- **Media, Synced Lyrics & WASAPI Loopback Visualizer**: Automatic Windows SMTC integration (`⇄` clickable multi-session switcher), LRC synced lyrics with English LTR and Arabic RTL alignment, beat-reactive ambient glow, and customizable Media backgrounds (Album Art Adaptive, Desktop Wallpaper Adaptive, 5 OLED Mood Presets, and Custom RGB with live preview).
- **Shelf, Horizontal Clipboard History & Vision OCR**: Drag-and-drop file shelf, searchable horizontal clipboard cards (text, color swatches, math/unit conversions, URLs, JSON, images), Windows OCR with optional Gemini Vision fallback for Arabic & English captures, and Quick Look Lightbox preview.
- **Floating Jiggle Basket & Local Transform Studio**: Shake your cursor while dragging files/images to pop open the cursor basket and run 9 local zero-cloud image/file transforms (`PNG`, `JPG`, `WebP`, resize, rotate, compress, PDF, etc.).
- **Lightshot-Style Smart Snip & Annotate**: Interactive region snip with dim backdrop, live dimensions badge, Arrow, Rectangle, Highlighter, Privacy Blur/Pixelate, Freehand Pen, Undo (`Ctrl+Z`), instant Copy, Save, Pin, or Send to AI (`Ctrl+Alt+X` / `Ctrl+Alt+O` / `Ctrl+Alt+G`).
- **Focus Pomodoro & Bundled Ambient Soundscapes**: Built-in Pomodoro cycles, streak & daily focus stats, Do Not Disturb sync, and 9 embedded real ambient soundscapes (`Cafe`, `Fireplace`, `Ocean`, `Rain Light`, `Rain Heavy`, `Rain Indoor`, `Rain Forest`, `Thunder`, `Wind`).
- **Ask AI (`Chat` & `Live` Screen Share)**: Clean Chat (Markdown + LaTeX formatting, personas, multi-turn history, voice dictation, Gemini TTS read-aloud) and low-latency Live Screen Share (`Ctrl+Alt+Space`).
- **App-Only Self-Telemetry**: Optional Notch telemetry pill tracking **Nens's own** RAM (MB), CPU (%), and PDH GPU engine usage with automatic background cache trimming.

### Android Companion (`NensCompanion`)
- **Live Screen Stream + Multi-Mode Trackpad**: Low-latency MJPEG desktop stream over DXGI Desktop Duplication (multi-adapter fixed + GDI fallback), monitor switching (`Display 1 / Display 2`), pinch-zoom, Relative Trackpad (`1-finger move`, `2-finger scroll/right-click`, `double-tap-hold drag`), Direct Touch mode, and Fullscreen mode.
- **Mobile Unicode Keyboard & Scrollable OLED Shortcut Bar**: Toggle `⌨ KB` to stream full **Arabic + English Unicode**, Backspace, and Enter directly to Windows, alongside one-tap shortcut chips (`Esc`, `Tab`, `Alt+Tab`, `Ctrl+C`, `Ctrl+V`, `Ctrl+Z`, `Ctrl+A`, `Win`, arrows).
- **Multi-Media Remote & Power Controls**: Control any active PC media session (`Play/Pause`, `Next/Prev`, volume slider, mute), Lock / Display Off / Sleep PC, capture full-resolution PC screenshots, and browse sandboxed `Desktop` / `Downloads` PC files.
- **Bidirectional Clipboard, Notification Sync & PC Battery Alerts**: Auto-sync copied text/images/screenshots between phone and PC, mirror Android notifications to the Windows Notch with inline Quick Reply, and receive PC battery alerts.
- **Unbreakable Auto-Reconnect**: Synchronous `.commit()` pairing persistence, multi-subnet UDP LAN discovery, instant cellular LAN-probe skip, and `ConnectivityManager.NetworkCallback` (`onLinkPropertiesChanged` + 30s heartbeat) with seamless fallback across **Local Wi-Fi → Cloudflare Tunnel → Tailscale**.

---

## Quick Start (For Regular Users)

1. Go to the **[v0.67-alpha Releases page](../../releases/tag/v0.67-alpha)** and download:
   - **`Nens-v0.67-alpha-Windows.zip`** (Windows 10/11 x64)
   - **`NensCompanion-v0.67-alpha.apk`** (Android 10+)
2. Extract `Nens-v0.67-alpha-Windows.zip` anywhere (for example `C:\Tools\Nens\`) — keep `Nens.exe` and the `assets/` folder together in the same directory.
3. Double-click **`Nens.exe`**.
   > **Windows SmartScreen Note:** Because `v0.67-alpha` is an unsigned open-source Alpha binary, Windows Defender SmartScreen may show *"Windows protected your PC"*. Click **More info → Run anyway** to launch.
4. Transfer `NensCompanion-v0.67-alpha.apk` to your Android phone and install it (allow *"Install unknown apps"* if prompted).
5. *(Optional)* Open **Settings (`⚙`) → AI & OCR** inside `Nens` and paste a free **[Google Gemini API Key](https://aistudio.google.com/apikey)** (stored encrypted locally via Windows DPAPI) to unlock Ask AI, Live Screen Share, Voice Dictation, and Vision OCR fallback. Everything else works 100% offline/locally without an API key.

---

## Step-by-Step Phone Pairing & Connectivity Guide

`Nens` automatically chooses the fastest available path between your PC and phone.

### Method 1 — Local Wi-Fi (Instant, Zero Extra Apps)
1. Ensure your PC and Android phone are on the **same Wi-Fi / router network**.
2. On Windows, open **Nens Settings → Phone Drop** (click **Auto-Fix Firewall** if Windows blocks inbound port `47821`).
3. Open **Nens Companion** on your phone, tap **Pair with PC (QR)**, and scan the QR code shown in `Nens Settings`.
4. Pairing credentials are saved locally on both devices — subsequent reconnects happen automatically.

### Method 2 — Over Mobile Data / Anywhere (Cloudflare Tunnel & Tailscale)

Choose either (or both!) for seamless 4G/5G connectivity away from home:

- **Option A — Automatic Cloudflare Quick Tunnel (Zero Config):**
  1. Place [`cloudflared.exe`](https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/) in `%LOCALAPPDATA%\MyNotch\bin\cloudflared.exe` (or beside `Nens.exe`) and enable **Cloudflare Remote Tunnel** in **Settings → Phone Drop**.
  2. `Nens` spawns a private HTTPS tunnel (`*.trycloudflare.com`) authenticated with your 256-bit Bearer token and automatically pushes updated tunnel URLs to your phone (`/pc-network-update`).
- **Option B — Tailscale Mesh VPN (Permanent Static IP):**
  1. Install **[Tailscale](https://tailscale.com/download)** on both your Windows PC and Android phone and sign in to the same free account on both.
  2. *(Recommended for permanent pairing)* In your **[Tailscale Machines Admin Console](https://login.tailscale.com/admin/machines)**, open `...` → **Disable key expiry** for both your PC and phone so your `100.x.y.z` IP never drops.
  3. Open **Settings → Phone Drop** on Windows and scan the updated QR code once so `Nens Companion` learns your PC's Tailscale IP.

### Android Permissions Guide

| Permission | What It Enables | Required? |
| :--- | :--- | :--- |
| **Notifications (`POST_NOTIFICATIONS`)** | Shows transfer progress, foreground sync status, and PC battery alerts | Recommended |
| **Notification Access** | Mirrors Android notifications into the Windows Notch and enables inline **Quick Reply** | Optional |
| **Accessibility Service + Display Over Other Apps** | Background Android → PC clipboard sync when copying text/links outside the app | Optional |
| **Photos & Media (`READ_MEDIA_IMAGES`)** | Auto-syncs new screenshots to the PC Shelf & lets `Nens` browse recent phone photos | Optional |
| **Unrestricted Battery** | Prevents aggressive OEM killers (e.g., Samsung One UI) from sleeping the background receiver | Recommended |
| **One-Time `READ_LOGS` (Power Users)** | Reliable Android 13+ background clipboard detection without Accessibility overlays: `adb shell pm grant com.mynotch.companion android.permission.READ_LOGS` | Optional |

---

## Build from Source

<details>
<summary><strong>Windows Desktop (<code>desktop/</code> — Rust + MSVC + Windows SDK)</strong></summary>

1. Install **Visual Studio 2022+** (Desktop development with C++ + Windows 10/11 SDK) and **[Rust (`rustup`)](https://rustup.rs/)**.
2. Open a Developer Command Prompt (or initialize `vcvars64.bat`) inside `desktop/`:
   ```powershell
   cd desktop
   cargo test -- --skip visual_
   cargo build --release
   ```
3. The compiled executable is written to `desktop/target/release/my_notch.exe`. Copy `my_notch.exe` (optionally renamed to `Nens.exe`) alongside `desktop/assets/`.

</details>

<details>
<summary><strong>Android Companion (<code>android/</code> — Kotlin + Android SDK 36 + JDK 17+)</strong></summary>

1. Open `android/` in **Android Studio** (or set `ANDROID_HOME` and `JAVA_HOME` to JDK 17+ / Android Studio `jbr`).
2. Build via Android Studio or Gradle (`Gradle 9.1.0`):
   ```powershell
   cd android
   gradle :app:assembleRelease
   ```
3. Output APK: `android/app/build/outputs/apk/release/app-release.apk`.

</details>

---

## Repository Layout

```text
Nens/
├── desktop/        # Native Rust + Direct2D Windows Notch application
│   ├── assets/     # Bundled ambient Focus MP3s
│   ├── src/        # Core state, renderer, Direct2D/DComp backend, Win32 hooks, widgets
│   ├── Cargo.toml
│   └── Cargo.lock
├── android/        # Native Kotlin Nens Companion Android app
│   ├── app/
│   ├── build.gradle.kts
│   ├── settings.gradle.kts
│   └── gradle.properties
├── docs/media/     # Lightweight showcase screenshots
├── .gitignore
├── LICENSE
└── README.md
```

---

## Troubleshooting & FAQ

- **Phone says *"PC unreachable"* on Home Wi-Fi:**
  - Open **Nens Settings → Phone Drop** and click **Auto-Fix Firewall** (or allow TCP/UDP port `47821` on Private networks in Windows Defender Firewall). Ensure both devices are not on an isolated Guest Wi-Fi SSID.
- **Background sync stops after a few minutes on Samsung / Xiaomi / OnePlus:**
  - Open App Info → Battery → set to **Unrestricted**, and disable *"Put unused apps to sleep"* in Android Device Care.
- **Windows Defender SmartScreen warning on first launch:**
  - `v0.67-alpha` is unsigned. Click **More info → Run anyway**, or build directly from `desktop/` source with `cargo build --release`.
- **Where are Nens settings and logs stored locally?**
  - Config & DPAPI-encrypted Gemini key: `%APPDATA%\MyNotch\config.json`
  - Logs: `%LOCALAPPDATA%\MyNotch\my_notch.log`
  - Default received phone files & recordings: `%USERPROFILE%\Downloads\MyNotch\Received\` and `%LOCALAPPDATA%\MyNotch\Recordings\`
