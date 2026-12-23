<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/nens_banner_dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="docs/media/nens_banner_light.png" />
  <img alt="Nens" src="docs/media/nens_banner_light.png" width="380" />
</picture>

<br />
<br />

**A native OLED Dynamic Island & desktop productivity hub for Windows 10/11.**

[![Release](https://img.shields.io/badge/Download-v1.6.0-38BDF8?style=for-the-badge)](https://github.com/lithooo/Nens/releases/tag/v1.6.0)
[![CI](https://img.shields.io/github/actions/workflow/status/lithooo/Nens/ci.yml?branch=main&style=for-the-badge&label=CI)](https://github.com/lithooo/Nens/actions/workflows/ci.yml)
[![Windows](https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078D6?style=for-the-badge&logo=windows)](https://github.com/lithooo/Nens/releases/latest)
[![Companion](https://img.shields.io/badge/Android-Nens%20Companion%20v5.3.0-34D399?style=for-the-badge&logo=android)](https://github.com/lithooo/Nens-Companion)
[![License: MIT](https://img.shields.io/badge/License-MIT-94A3B8?style=for-the-badge)](LICENSE)

<br />

<a href="https://github.com/lithooo/Nens/releases/download/v1.6.0/Nens-v1.6.0-Setup.exe"><img src="https://img.shields.io/badge/Download_Installer-Nens_v1.6.0_Setup-0EA5E9?style=for-the-badge&logo=windows" alt="Download Windows Installer" /></a>&nbsp;
<a href="https://github.com/lithooo/Nens/releases/download/v1.6.0/Nens-v1.6.0-Windows-Portable.zip"><img src="https://img.shields.io/badge/Portable_ZIP-Standalone_EXE-1E293B?style=for-the-badge" alt="Download Portable ZIP" /></a>&nbsp;
<a href="https://github.com/lithooo/Nens-Companion/releases/latest"><img src="https://img.shields.io/badge/Android_Companion-v5.3.0_APK-10B981?style=for-the-badge&logo=android" alt="Get Android Companion" /></a>

</div>

---

**Nens** brings GPU-accelerated, spring-animated Dynamic Island controls to the top edge of your Windows desktop in pure `#000000` OLED style — uniting live media & synced lyrics, per-app volume mixing, a drag-and-drop file shelf & smart clipboard, Ask AI (`Chat` & `Live`), a 9-channel Focus sound mixer, native screen/GIF recording, system vitals widgets, and encrypted 4-route continuity with **[Nens Companion for Android](https://github.com/lithooo/Nens-Companion)**.

> [!TIP]
> Pair **Nens** with **[Nens Companion (`v5.3.0`)](https://github.com/lithooo/Nens-Companion)** to stream your desktop screen with 3-finger trackpad control, route PC audio to your phone, mirror notifications with inline reply, and transfer files over USB, Wi-Fi, Tailscale, or Cloudflare Tunnel.

---

## Showcase

<div align="center">

| Media Player & Instant Audio Output | Smart Shelf & Clipboard History |
| :---: | :---: |
| ![Nens Media and Audio Output](docs/media/showcase_media_lyrics.gif) | ![Nens Shelf and Clipboard](docs/media/showcase_shelf_phone.gif) |
| *Live playback controls, reactive album glow & 1-click output switching* | *Category-filtered file tray, quick previews & color/link clipboard cards* |

| Ask AI (`Chat` & `Live` Screen Share) | Focus Studio & 9-Channel Sound Mixer |
| :---: | :---: |
| ![Nens Ask AI](docs/media/showcase_ask_ai.gif) | ![Nens Focus Studio](docs/media/showcase_focus.gif) |
| *Streaming Gemini & local Ollama/LM Studio with Markdown, code & OCR* | *Pomodoro, custom timers, stopwatch & equal-power ambient soundscapes* |

| Screen & GIF Recorder | Widgets Bento & Quick Actions |
| :---: | :---: |
| ![Nens Recorder](docs/media/showcase_recorder.gif) | ![Nens Widgets](docs/media/showcase_widgets.gif) |
| *Region, window & full-screen MP4/GIF capture with loopback + mic mix* | *Weather, tabular clock, live CPU/RAM/GPU vitals & 1-tap PC toggles* |

</div>

---

## Highlights

| Area | What You Get |
| :--- | :--- |
| **Pure OLED Motion** | Attached Notch or floating Dynamic Island, critically damped spring physics, bottom-edge resize, fullscreen/Gaming Mode auto-hide, living mascot eyes, and English / Arabic (`العربية`) RTL mirroring. |
| **Media & System Audio** | Multi-player media switching, synced lyrics (split view or floating capsule), per-app volume sliders with live peak meters, instant output switching, and 48 kHz PC-to-phone audio streaming. |
| **Smart Shelf & Basket** | Unified `Files`, `Clipboard`, and `Phone` views with category filters, real image/video/PDF thumbnails, drag-out previews, mouse-jiggle drop basket, and built-in media/PDF Transform tools. |
| **Ask AI & Annotation** | Streaming chat & full-duplex Live screen share with Google Gemini or local Ollama / LM Studio, Lightshot-style region snipping, and offline English / Arabic OCR. |
| **Focus, Widgets & Prayer** | Pomodoro/Timer/Stopwatch with DND sync, 9 embedded ambient soundscapes, interactive 8-direction resizable Bento widget grid (`1×1`–`3×3`) with drag-to-float & drag-to-Notch docking, live weather & overlap-free system vitals, screen/GIF recorder with Quick Trim, and offline Prayer times with celestial arc. |
| **Encrypted Continuity** | Zero-trust authenticated sync (`AES-256-GCM`) with Android notifications + inline reply, bidirectional clipboard, PC file browsing, and automatic failover across 4 network routes. |

---

## Encrypted 4-Route Continuity

```mermaid
flowchart LR
    PC["Windows PC (Nens v1.6.0)"]
    R1["USB ADB · Wired"]
    R2["Local Wi-Fi · LAN"]
    R3["Tailscale · Mesh"]
    R4["Cloudflare · HTTPS 443"]
    PH["Android (Nens Companion v5.3.0)"]

    PC <-->|"AES-256-GCM"| R1 <--> PH
    PC <-->|"AES-256-GCM"| R2 <--> PH
    PC <-->|"AES-256-GCM"| R3 <--> PH
    PC <-->|"AES-256-GCM"| R4 <--> PH
```

> [!NOTE]
> All 9 ambient audio tracks and brand assets are embedded inside the single `Nens.exe` executable — no external asset folder is required for portable use.

---

<details>
<summary><strong>Quick Start & 4-Route Pairing Guide</strong></summary>

### Install on Windows
1. **Installer (Recommended):** Download **`Nens-v1.6.0-Setup.exe`** from **[GitHub Releases](https://github.com/lithooo/Nens/releases/tag/v1.6.0)** and run it (includes optional Windows startup and Port `47821` firewall rules).
2. **Portable ZIP:** Download **`Nens-v1.6.0-Windows-Portable.zip`**, extract, and launch **`Nens.exe`**.
3. Complete the 3-step onboarding to choose your closed Notch silhouette & OLED theme, target display, and favorite dock tabs — and optionally connect a **[Google Gemini API key](https://aistudio.google.com/apikey)** (stored encrypted via Windows DPAPI) or a local Ollama / LM Studio endpoint in Settings.

### Pair Android Companion
1. **Local Wi-Fi (Instant LAN):** Connect PC and phone to the same Wi-Fi, allow Port `47821` in **Nens Settings → Phone Drop** (automatic with the installer), and scan the pairing QR code in **Nens Companion**.
2. **USB ADB (Zero-Latency Wired):** Connect over USB-C with `adb reverse tcp:47821 tcp:47821` for wired transfers and desktop streaming.
3. **Tailscale Mesh:** Sign into **[Tailscale](https://tailscale.com/download)** on both devices and rescan the pairing QR to unlock direct encrypted access off-LAN.
4. **Cloudflare Tunnel (Mobile Data Failover):** Place `cloudflared.exe` beside `Nens.exe` (or in `%LOCALAPPDATA%\MyNotch\bin\`) and enable **Cloudflare Tunnel** (Quick or Named custom domain) in **Nens Settings → Phone Drop**.

</details>

<details>
<summary><strong>Build from Source</strong></summary>

1. Install **Visual Studio 2022+** (*Desktop development with C++* + Windows 10/11 SDK) and **[Rust (`rustup`)](https://rustup.rs/)**.
2. From an MSVC `x64` Developer Command Prompt:
   ```powershell
   cargo test --locked -- --skip visual_
   cargo build --release --locked
   ```
3. Standalone output binary: **`target\release\Nens.exe`**.

</details>

<details>
<summary><strong>Technical Architecture & Repository Layout</strong></summary>

- **Rendering & Windowing:** Native Win32 (`x86_64`), Direct3D 11, Direct2D, DirectWrite, and DirectComposition swapchain with strict click-through hit-testing outside unstretched bounds.
- **Audio, Video & Platform APIs:** Windows SMTC media control, WASAPI per-app volume/peak metering & loopback capture, Media Foundation H.264/GIF encoding & transforms, WinRT OCR, and Windows DPAPI secret encryption.

```text
Nens/
├── .github/workflows/   # CI checks & automated Portable ZIP + Inno Setup releases
├── assets/              # Multi-resolution icon & 9 embedded Focus ambient tracks
├── docs/media/          # Theme-adaptive brand marks & showcase GIFs
├── installer/           # Inno Setup 6 script & WinGet manifests
├── src/                 # Modular Win32, Direct2D/DComp, WASAPI, Media Foundation & widget code
├── build.rs             # Embeds PE version metadata & application icons
├── Cargo.toml
└── Cargo.lock
```

</details>
