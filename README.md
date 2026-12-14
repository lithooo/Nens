<div align="center">

<img src="docs/media/nens_icon_oled.png" alt="Nens OLED Icon" width="96" />

<br />

<img src="docs/media/nens_banner.png" alt="Nens Banner" width="340" />

**A native Rust + Direct2D OLED Dynamic Island & productivity hub for Windows 10/11.**

[![Release](https://img.shields.io/badge/Release-v1.0.0-38BDF8?style=for-the-badge)](https://github.com/lithooo/Nens/releases/tag/v1.0.0)
[![CI](https://img.shields.io/badge/CI-Passing-22C55E?style=for-the-badge)](https://github.com/lithooo/Nens/actions/workflows/ci.yml)
[![Windows](https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078D6?style=for-the-badge&logo=windows)](https://github.com/lithooo/Nens/releases)
[![Rust](https://img.shields.io/badge/Desktop-Rust%20%2B%20Direct2D-F97316?style=for-the-badge&logo=rust)](#build-from-source)
[![Companion](https://img.shields.io/badge/Android%20Companion-Nens--Companion-34D399?style=for-the-badge&logo=android)](https://github.com/lithooo/Nens-Companion)
[![License: MIT](https://img.shields.io/badge/License-MIT-94A3B8?style=for-the-badge)](LICENSE)

</div>

---

**Nens** brings GPU-accelerated DirectComposition critically damped spring physics to the top edge of your Windows desktop in pure `#000000` OLED style — uniting live SMTC media controls, synced lyrics, WASAPI per-app volume mixing with live VU peak meters & output switching, a drag-and-drop Shelf & Phone Received file grid with horizontal Clipboard history, Lightshot-style annotation & offline OCR, a persistent Notification Inbox with inline Quick Reply, a 9-channel Focus soundscapes mixer + Pomodoro/Timer/Stopwatch, Ask AI (`Chat` & `Live`) with local Ollama/LM Studio support, native Media Foundation screen/GIF recording & file transforms, a Bento Widgets dashboard, celestial Egyptian Prayer times, and encrypted 4-route continuity with **[Nens Companion for Android](https://github.com/lithooo/Nens-Companion)**.

> **Looking for the Android Companion app?** Download the signed APK from **[github.com/lithooo/Nens-Companion](https://github.com/lithooo/Nens-Companion)**.

---

## Live `v1.0.0` Showcase

<div align="center">

| Media Player + Synced Lyrics Split View | Smart Shelf & Phone Received Files Grid |
| :---: | :---: |
| ![Nens Media & Synced Lyrics](docs/media/showcase_media_lyrics.gif) | ![Nens Shelf & Phone](docs/media/showcase_shelf_phone.gif) |

| Widgets Bento (Weather · Clock · System Vitals) | Ask AI (Markdown · Code · Local & Gemini) |
| :---: | :---: |
| ![Nens Widgets](docs/media/showcase_widgets.gif) | ![Nens Ask AI](docs/media/showcase_ask_ai.gif) |

| Screen & GIF Recorder + Audio Dropdowns | Celestial Prayer Arc (Arabic RTL & Hijri) |
| :---: | :---: |
| ![Nens Recorder](docs/media/showcase_recorder.gif) | ![Nens Prayer](docs/media/showcase_prayer.gif) |

</div>

---

## Key Features (`v1.0.0`)

### Pure OLED Dynamic Notch & Liquid Motion
- **Pure `#000000` OLED & Borderless Squircles**: Built natively in Rust on D3D11 + Direct2D + DirectComposition with `#121214` / `#1A1A1D` borderless surfaces, subtle specular rim-light, and zero heavy box borders.
- **Rock-Solid Carousel & Spring Choreography**: Wrap-around horizontal tab carousel with parallax + `0.96 → 1.0` scale crossfades, locked bottom border during horizontal swipes, bottom-edge drag-to-resize height (`Compact` / `Standard` / `Wide`), strict `WM_NCHITTEST` click-through outside unstretched borders, and lockstep fullscreen / Gaming Mode suppression.
- **Living Mascot Eyes & Side Dynamic Islands**: Context-aware mascot expressions (cursor drag tracking, low-battery alert, Pomodoro focus, late-night drowsy, transfer joy) and detached horizontal Side Dynamic Islands (Focus / Timer / Stopwatch on the **Left**, Screen Recording on the **Right**).
- **Bilingual English & Arabic (`العربية`) RTL**: Full UI localization with automatic horizontal coordinate mirroring and *Sakkal Majalla* Arabic typography.

### Media, Synced Lyrics & System Audio
- **SMTC Multi-Session Player & Synced Lyrics**: Switch active media sources, scrub with hover timestamp tooltips, enjoy Media-only optional reactive album-art glow, and view synced LRC lyrics in a split pane or floating collapsed capsule (`Ctrl+Wheel` font scaling, Arabic RTL padding).
- **Per-App WASAPI Mixer & Output Switcher**: Adjust per-app playback volumes with live `IAudioMeterInformation` VU peak meters (cleanly deduplicated with background system/helper processes filtered out) and switch Windows default audio outputs inline or remotely from Android.
- **Seamless PC Audio → Phone Loopback Streaming**: Active-only 48 kHz stereo IMA-ADPCM (`NENS_ADPCM_48K_V1`) streaming with `WasapiDefaultDeviceWatcher` + keepalive frames during output switchover so audio handoff never drops or times out.

### Smart Shelf, Phone Continuity & Transform Studio
- **Unified Shelf & Phone Received Grid**: Both `Shelf → Files` and `Shelf → Phone` share the fast category filter bar (`All | Images | Videos | PDFs | Audio`, plus `Pinned` on Files), multi-select `ZIP` packing, real image/video/PDF thumbnails, Quick Look lightbox (`Space` / double-click), and drag-out ghost thumbnails.
- **Horizontal Smart Clipboard**: Detects `#HEX`/`RGB`/`HSL` colors with swatches, inline math/unit expressions, rich URL previews, code/JSON, and file paths, with `Ctrl+F` search, 1-tap QR share, and AR↔EN translation.
- **Floating Mouse-Jiggle Basket & Transform Studio**: Shake your cursor while dragging files to reveal the `328×204` OLED drop basket (`Files Tray`, `Transform`, `Send to Phone`, `Ask AI`), plus native Media Foundation video/audio compression, trimming, muting, GIF conversion, PDF page tools, and image resizing/conversion.

### Ask AI, Focus Studio, Widgets, Recorder & Prayer
- **Ask AI (`Chat` & `Live`)**: Streaming Gemini SSE chat + full-duplex WebSocket Gemini Live screen share, Markdown/LaTeX/code rendering, Lightshot-style Snip annotation, offline EN/AR OCR, and local **Ollama / LM Studio** provider support.
- **Focus Studio**: `Pomodoro | Timer | Stopwatch` with lap splits, custom `MM:SS` timers, DND sync, and a 9-channel equal-power crossfaded ambient sound mixer (`Cafe`, `Fireplace`, `Ocean`, `Rain Light/Heavy/Indoor/Forest`, `Thunder`, `Wind`).
- **Widgets Bento**: Live Open-Meteo local weather, tabular clock & date, System Vitals (`CPU`, `RAM`, `GPU`, `BAT` + Nens process footprint), and Quick Actions (`Mute Mic`, `Lock PC`, `DND`, `Bluetooth`).
- **Screen & GIF Recorder**: Region, Window, or Full-Screen capture in H.264 MP4 or 232-color GIF89a with WASAPI loopback + mic mixing, OLED **System Audio Output** & **Microphone** dropdown menus, optional Notch exclusion, and post-recording Quick Trim.
- **Celestial Prayer Times**: Offline Egyptian General Authority calculation, Kuwaiti Hijri date, Qibla bearing, celestial sun/moon arc, and gentle reminders.

---

## Quick Start & Installation

### Option 1: Windows Installer (Recommended)
1. Download **`Nens-v1.0.0-Setup.exe`** from **[GitHub Releases](https://github.com/lithooo/Nens/releases/tag/v1.0.0)**.
2. Run the installer (optional **Launch at Windows login** and **Allow Nens Phone Drop in Windows Firewall (Port 47821)** tasks are built in).

### Option 2: Standalone Portable ZIP
1. Download **`Nens-v1.0.0-Windows-Portable.zip`** from **[GitHub Releases](https://github.com/lithooo/Nens/releases/tag/v1.0.0)**.
2. Extract and run **`Nens.exe`** anywhere — all 9 ambient audio tracks and brand assets are embedded inside `Nens.exe` (`assets/` folder not required).
3. Follow the 3-step onboarding wizard to pick Notch vs. Dynamic Island style, optionally enter a **[Google Gemini API Key](https://aistudio.google.com/apikey)** (stored encrypted via Windows DPAPI) or local Ollama endpoint, and pair your Android phone.

---

## Android Companion Pairing Guide (4 Seamless Routes)

`Nens` and **[Nens Companion](https://github.com/lithooo/Nens-Companion)** communicate over authenticated HTTP/1.1 (`Bearer <256-bit-token>`) with `X-Nens-Enc: aes256gcm-v2` (AAD + replay guard + chunked stream encryption) and automatically select the best route:

1. **Local Wi-Fi + UDP Auto-Discovery (Instant, Lowest Latency)**
   - Connect PC and Android to the same Wi-Fi.
   - In **Nens Settings → Phone Drop**, click **Allow Port** (*Allow Nens in Windows Firewall (Port 47821)*) once.
   - Open **Nens Companion**, tap **Scan QR**, and scan the QR code in Nens Settings. `MYNOTCH_DISCOVER` / `MYNOTCH_ANNOUNCE` UDP beacons automatically track router DHCP IP changes.
2. **Tailscale Mesh (`100.64.0.0/10`)**
   - Install **[Tailscale](https://tailscale.com/download)** on Windows and Android under the same account and rescan the pairing QR code so Nens Companion stores your PC's Tailscale IP for direct encrypted access off-LAN.
3. **Cloudflare Quick Tunnel (HTTPS 443 Mobile Data Failover)**
   - Place `cloudflared.exe` in `%LOCALAPPDATA%\MyNotch\bin\cloudflared.exe` (or beside `Nens.exe`) and toggle **Cloudflare Tunnel** in **Nens Settings → Phone Drop** for an automatic `*.trycloudflare.com` endpoint.
4. **Named Cloudflare Tunnel (Fixed Custom Domain + DPAPI Token)**
   - Enter your fixed Cloudflare Tunnel hostname and tunnel token in **Nens Settings → Phone Drop** (the token is encrypted at rest via Windows DPAPI and never logged or written to `config.json`).

---

## Build from Source

1. Install **Visual Studio 2022+** (Desktop development with C++ + Windows 10/11 SDK) and **[Rust (`rustup`)](https://rustup.rs/)**.
2. From an MSVC `x64` Developer Command Prompt (`vcvars64.bat`):
   ```powershell
   cargo test --locked -- --skip visual_
   cargo build --release --locked
   ```
3. Release binary output: **`target\release\Nens.exe`** (standalone single-file executable with embedded `assets/nens.ico` and `VS_VERSION_INFO`).

---

## Repository Layout

```text
Nens/
├── .github/workflows/   # ci.yml (check + unit tests) & release.yml (Portable ZIP + Inno Setup + SHA256SUMS)
├── assets/              # nens.ico multi-res icon & 9 embedded Focus ambient MP3s
├── docs/media/          # Official brand marks & animated v1.0.0 showcase GIFs
├── installer/           # NensSetup.iss (Inno Setup 6) & WinGet manifests (lithooo.Nens)
├── src/                 # Modular Win32, Direct2D/DComp, WASAPI, Media Foundation, WinRT & widget sources
├── build.rs             # Embeds PE VS_VERSION_INFO (Nens 1.0.0.0) & multi-res RT_ICON / RT_GROUP_ICON
├── Cargo.toml
└── Cargo.lock
```
