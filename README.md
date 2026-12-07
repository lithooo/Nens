<div align="center">

# Nens

**A native Rust + Direct2D OLED Dynamic Notch & productivity hub for Windows 10/11.**

[![Release](https://img.shields.io/badge/Release-Alpha%20v0.80.0-38BDF8?style=for-the-badge)](https://github.com/lithooo/Nens/releases)
[![CI](https://github.com/lithooo/Nens/actions/workflows/ci.yml/badge.svg)](https://github.com/lithooo/Nens/actions/workflows/ci.yml)
[![Windows](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D6?style=for-the-badge&logo=windows)](https://github.com/lithooo/Nens/releases)
[![Rust](https://img.shields.io/badge/Desktop-Rust%20%2B%20Direct2D-F97316?style=for-the-badge&logo=rust)](#build-from-source)
[![Companion](https://img.shields.io/badge/Android%20Companion-Nens--Companion-34D399?style=for-the-badge&logo=android)](https://github.com/lithooo/Nens-Companion)
[![License: MIT](https://img.shields.io/badge/License-MIT-94A3B8?style=for-the-badge)](LICENSE)

</div>

---

**Nens** brings GPU-accelerated DirectComposition spring physics to the top edge of your Windows desktop in pure `#000000` OLED style — uniting live media controls, synced lyrics, WASAPI per-app volume mixing with live VU peak meters & audio output switching, a drag-and-drop shelf with category filters and horizontal clipboard history, Lightshot-style annotation & OCR, a persistent Notification Inbox with inline Quick Reply, a multi-channel Focus soundscapes mixer, Ask AI with selectable Markdown/code text, multi-format local file transforms, and encrypted real-time continuity with **[Nens Companion for Android](https://github.com/lithooo/Nens-Companion)**.

> **Looking for the Android Companion app?** Get it from the dedicated companion repository: **[github.com/lithooo/Nens-Companion](https://github.com/lithooo/Nens-Companion)**.

---

## Showcase

<div align="center">

| Media, Synced Lyrics & Ambient Glow | Horizontal Side Dynamic Islands (Focus Left · Record Right) |
| :---: | :---: |
| ![Nens Media & Synced Lyrics](docs/media/notch-media-lyrics.png) | ![Nens Horizontal Side Dynamic Islands](docs/media/notch-focus-islands.png) |

| Smart Shelf & Horizontal Clipboard History | Ask AI & Live Screen Share |
| :---: | :---: |
| ![Nens Shelf & Clipboard](docs/media/notch-shelf-clipboard.png) | ![Nens Ask AI & Live](docs/media/notch-ai-live.png) |

| Studio Recorder & Focus Pomodoro |
| :---: |
| ![Nens Recorder & Focus](docs/media/notch-recorder-focus.png) |

</div>

---

## Key Features (`v0.80.0`)

- **iOS / Nusa Liquid Motion**: Wrap-around carousel physics with parallax & `0.96 → 1.0` scale crossfades, continuous shortest-path worm pagination pill, spring-driven sliding indicators across all segmented controls, per-tab expanded width/height morphing synchronized with `WM_NCHITTEST` & `SetWindowRgn`, matched-geometry transitions for Album Art expand/collapse glide & Quick Look lightbox expansion, and cursor-tracked OLED radial card spotlights.
- **Reworked Floating Basket, Transform Studio & Native Media Foundation Video Editing**: Clean `328×204` OLED mouse-jiggle Basket with specular rim-light and crisp *"Send to Phone"* typography; redesigned DPI/work-area-aware `620×616` Transform Studio with hero preview thumbnails, dynamic squircle action grid, non-overlapping presets, animated status capsule, and **native Windows Media Foundation (`IMFSourceReader`/`IMFSinkWriter`) `.mp4/.mov/.wmv` Compress, Resize, Mute, Trim, GIF & Audio extraction** with zero FFmpeg requirement (plus 1-click portable `ffmpeg.exe` install).
- **Quick Timer & Stopwatch + Left Side Dynamic Island**: Switched-mode Focus tab (`Pomodoro | Timer | Stopwatch`) featuring a subtle completion tone + detached OLED Toast on countdown completion, stopwatch lap splits (`mm:ss.d`), and live Odometer readout with Pause/Reset controls directly on the Left Side Dynamic Island.
- **LAN Security Hardening (`aes256gcm-v2`, Replay Guard & Strict LAN Mode)**: Authenticated `X-Nens-Enc: aes256gcm-v2` with Windows CNG AAD (`METHOD PATH|TS`), `±30s` `X-Nens-Ts` replay window, bounded `NonceReplayCache`, backward-compatible `v1` support, an opt-in **Strict LAN Encryption** toggle (`426 Upgrade Required` for unencrypted non-streaming LAN requests), and 1-click **Unpair & Rotate** token invalidation.

- **Modular Windows Architecture (`src/app/`)**: Refactored Notch state, rolling odometer counters, horizontal Side Dynamic Islands, frame layout/telemetry, and UI actions into clean dedicated modules under `src/app/` with isolated `#[cfg(test)]` temporary data directories.
- **Remote Screen Brightness, Power Controls & Wake-on-LAN MAC Discovery**: Control laptop LCD (`\\.\LCD` IOCTL) and external DDC/CI (`dxva2.dll`) display brightness smoothly from Android (`POST /remote/brightness` and `GET /remote/status` `brightness_pct`), safely trigger delayed PC **Shutdown** and **Restart** (`SE_SHUTDOWN_NAME` + HTTP `200` ACK before delayed `InitiateSystemShutdownExW`), and automatically publish the host's primary physical MAC (`pc_mac`) across QR pairing, UDP beacons, `/ping`, and `/remote/status` for one-tap Wake-on-LAN.

- **Dynamic Notch, Drag-to-Resize & Horizontal Side Islands**: Pure `#000000` OLED + borderless `#121214`/`#1A1A1D` squircles powered by D3D11/Direct2D/DirectComposition spring physics, localized magnetic edge pull, strict `WM_NCHITTEST` click-through outside unstretched borders, **bottom-edge Drag-to-Resize Notch height** (`Compact` / `Standard` / `Wide`), elastic worm pagination dots aligned cleanly to dock dots, tactile button bounce springs, and lockstep fullscreen auto-hide.
- **Persistent Notification Inbox & Inline Quick Reply**: Header Bell icon with unread badge opens a spring-animated drawer collecting up to 25 recent phone, Windows, and call notifications (5s dedup) with inline Quick Reply, Dismiss, and Clear All actions.
- **Audio Output Switcher, Per-App VU Meters & Synced Lyrics**: Built-in Windows SMTC multi-session switcher, synced LRC lyrics (English LTR & Arabic RTL, `Ctrl+Wheel` resize, edge fade masks, scrub timestamp tooltip), active-only 5-band WASAPI loopback visualizer, beat-reactive ambient glow, spring-animated **Per-App WASAPI Volume Mixer** (`IAudioSessionManager2` / `ISimpleAudioVolume`) with real-time **VU peak meters** (`IAudioMeterInformation`), and an inline **Audio Output Switcher** (`IPolicyConfig`) synchronized live with Android Companion (`GET /remote/audio-outputs`, `POST /remote/audio-output`).
- **Floating Mouse-Jiggle Basket & Multi-Format Transform Studio**: Shake your cursor while dragging files/images to pop open the frameless OLED basket (`Drop`, `Transform`, `Send to Phone`, `Ask AI`). Transform Studio dynamically adapts to **Images**, **PDFs** (via WinRT `Windows.Data.Pdf`), **Videos/Audio** (native WAV + auto-detected `ffmpeg`), and **Archives/General** files with live rolling-odometer size readouts.
- **Shelf Category Filters & OLED Skeleton Shimmer**: Filter Shelf files (`All | Images | PDFs | Audio | Pinned`) while preserving underlying indices, paired with smooth OLED skeleton shimmer loaders during async phone gallery fetches, Ask AI first-token streaming, and lyrics loading.
- **Multi-Channel Ambient Focus Mixer**: Simultaneous 9-sound equal-power crossfaded audio mixer (`Cafe`, `Fireplace`, `Ocean`, `Rain Light`, `Rain Heavy`, `Rain Indoor`, `Rain Forest`, `Thunder`, `Wind`) in a **horizontal scrollable OLED mixer strip** with independent per-sound volume sliders, custom mixes, custom local audio track support, Pomodoro timer, and DND sync.
- **Ask AI (`Chat` & `Live`) with Selectable Text**: Markdown, LaTeX math, syntax-highlighted code blocks, Arabic RTL & English LTR **mouse-selectable AI response text** (`Ctrl+C` + right-click Copy), inline AR↔EN translator capsule, Gemini Neural TTS, and full-duplex WebSocket Gemini Live screen share.
- **Live Cursor Compositing, Security Hardening & CI**: Remote screenshots and MJPEG screen streams composite the real Windows mouse cursor (DIB black/white mask alpha recovery + vector fallback) over both DXGI Desktop Duplication and GDI paths; cached Windows CNG BCrypt `BCRYPT_ALG_HANDLE` speeds up `AES-256-GCM` LAN payloads (`X-Nens-Enc: aes256gcm`), alongside a 24-connection concurrent TCP cap and GitHub Actions CI (`cargo check` + `cargo test`).

---

## Quick Start & Installation

1. Download **`Nens.exe`** (or the latest release archive) from **[Releases](https://github.com/lithooo/Nens/releases)** (and grab the APK from **[Nens Companion Releases](https://github.com/lithooo/Nens-Companion/releases)**).
2. **`Nens.exe` is standalone (single-file portable)**: all 9 ambient Focus audio loops in `assets/sounds/` are embedded into the binary at compile time via `include_bytes!`, so **no external `assets/` folder is required beside `Nens.exe`**.
3. Launch **`Nens.exe`** (if Windows SmartScreen prompts for an unsigned Alpha binary, choose **More info → Run anyway**).
4. Follow the **3-step onboarding wizard** to pick Notch vs. Dynamic Island style, optionally add your **[Google Gemini API Key](https://aistudio.google.com/apikey)** (stored encrypted via Windows DPAPI), and pair your Android phone.

---

## Companion Pairing Guide (3 Seamless Paths)

`Nens` and **[Nens Companion](https://github.com/lithooo/Nens-Companion)** communicate over authenticated HTTP/1.1 (`Bearer <256-bit-token>`) with optional **AES-256-GCM** LAN encryption and automatically pick the fastest available route:

### 1. Local Wi-Fi + UDP Auto-Discovery (Instant, Zero Extra Setup)
1. Connect your Windows PC and Android phone to the **same Wi-Fi network**.
2. Open **Nens Settings → Phone Drop** (click **Auto-Fix Firewall** once if Windows Firewall blocks inbound port `47821`).
3. Open **Nens Companion**, tap **Scan QR**, and point at the QR code in `Nens Settings`.
4. If your router reassigns LAN DHCP IPs later, `Nens Companion` broadcasts `MYNOTCH_DISCOVER` UDP probes to self-heal automatically.

### 2. Cloudflare Quick Tunnel (HTTPS 443 — Works Anywhere on 4G/5G)
1. Place [`cloudflared.exe`](https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/) in `%LOCALAPPDATA%\MyNotch\bin\cloudflared.exe` (or beside `Nens.exe`).
2. Enable **Cloudflare Remote Tunnel** in **Nens Settings → Phone Drop**.
3. `Nens` opens a private `*.trycloudflare.com` tunnel authenticated with your 256-bit token and pushes updated tunnel URLs to your phone automatically.

### 3. Tailscale Mesh Fallback (`100.64.0.0/10`)
1. Install **[Tailscale](https://tailscale.com/download)** on both Windows and Android under the same account.
2. *(Recommended)* Disable key expiry for both devices in the Tailscale admin console so your `100.x.y.z` address remains permanent.
3. Rescan the pairing QR code once so `Nens Companion` records your PC's Tailscale IP as an automatic fallback whenever you leave Wi-Fi.

---

## Build from Source

1. Install **Visual Studio 2022+** (Desktop development with C++ + Windows 10/11 SDK) and **[Rust (`rustup`)](https://rustup.rs/)**.
2. From an MSVC `x64` Developer Command Prompt (`vcvars64.bat`):
   ```powershell
   cargo test -- --skip visual_
   cargo build --release
   ```
3. Binary output: `target\release\my_notch.exe` (completely standalone single-file executable; all 9 Focus audio assets in `assets/` are embedded at compile time via `include_bytes!`).

---

## Repository Layout

```text
Nens/
├── .github/workflows/ci.yml  # Windows Rust check & unit tests CI
├── assets/                   # 9 ambient Focus MP3 loops embedded into the binary
├── docs/media/               # Desktop showcase screenshots
├── src/                      # Modular Win32, Direct2D/DComp, WASAPI, WinRT & widget sources
├── Cargo.toml
└── Cargo.lock
```
