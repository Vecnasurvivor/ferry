<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="design/brand/logo/ferry-logo-horizontal-dark.svg">
  <img alt="Ferry" src="design/brand/logo/ferry-logo-horizontal.svg" width="300">
</picture>

### Your Android phone, on your computer. For you, and for your AI agents.

See and control your phone from your laptop. Read and send texts, take calls, grab photos, move files.<br>
No cable, no account, no cloud. And when you want, let your AI agents use the phone too, with you holding the leash.

[![Release](https://img.shields.io/github/v/release/Vecnasurvivor/ferry?include_prereleases&label=release&color=1463F3)](https://github.com/Vecnasurvivor/ferry/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-1463F3)](LICENSE)
![Platforms](https://img.shields.io/badge/runs%20on-Linux%20%C2%B7%20Windows%20%C2%B7%20Android%2011%2B-11151C)
![Made with Rust and Kotlin](https://img.shields.io/badge/made%20with-Rust%20%2B%20Kotlin-11151C)

[**Website**](https://getferry.vercel.app) · [**Download**](#install) · [**Features**](docs/features.md) · [**For AI agents**](#let-ai-agents-use-your-phone) · [**How it works**](#how-it-works) · [**Docs**](docs/README.md)

<img src="docs/images/pair.png" alt="Ferry on the computer: scan a QR code with your phone and you are connected" width="820">

</div>

---

## Why Ferry

I wanted my phone on my laptop screen the way scrcpy does it, but without a USB cable, and without signing up for a remote-desktop account that sends my screen through someone else's servers. Then I wanted my AI agents to use the phone too, without handing them the keys to my bank app.

Nothing did all of that, so I built Ferry:

| | **Ferry** | scrcpy | AnyDesk / TeamViewer | Phone Link |
|---|:---:|:---:|:---:|:---:|
| Works without a cable | ✅ | needs adb setup | ✅ | ✅ |
| No account, no cloud | ✅ | ✅ | ❌ | ❌ |
| Texts and calls from the computer | ✅ | ❌ | ❌ | ✅ |
| Linux | ✅ | ✅ | ✅ | ❌ |
| AI agents can use the phone, safely | ✅ | ❌ | ❌ | ❌ |
| Open source | ✅ MIT | ✅ | ❌ | ❌ |

## Features

**📱 Your phone on your screen.** Live video of your phone in a window, pop-out or fullscreen. Click to tap, scroll to swipe, type with your real keyboard. Back, Home, Recents, volume, power, rotate and screenshot are one click away.

**💬 Texts and calls.** Read your conversations and reply from the computer. A dial pad for new calls, your call history, and a pop-up with Answer and Decline when the phone rings.

**🖼️ Photos, files, clipboard.** Browse your phone's photos and save them. Drop files on the window to send them to the phone. Copy on one, paste on the other.

**🔔 Notifications.** Your phone's notifications show up on the computer. Reply or dismiss right there.

**🤖 AI agents, on a leash.** Ferry is also an [MCP](https://modelcontextprotocol.io) server, so Claude Code, Codex or any MCP client can look at your phone, tap, type, read and send texts. You choose Allow, Ask or Block for each kind of action, approve on the phone or the computer, and pause everything with one switch.

**🛡️ Private by design.** Phone and computer talk directly, end-to-end encrypted. Banking, wallet and password apps are never shown to agents. Read-only mode, a kill switch, and a log of everything agents did.

**🌍 Anywhere (beta).** Away from home? Reach your phone over mobile data through an encrypted tunnel.

👉 The [full feature guide](docs/features.md) walks through each one: what it does, how to use it, and its limits.

<div align="center">
<img src="docs/images/agents-safety.png" alt="The Agents tab: pause all agents, read-only mode, a pause before each tap, and the switch that lets agents use this computer" width="820">
<br><sub>You decide what agents may do. Everything they do shows up in Activity.</sub>
</div>

## Install

Ferry has two parts, the **phone app** and the **computer app**. Get both from the [latest release](https://github.com/Vecnasurvivor/ferry/releases/latest).

> **iPhone?** Not possible: iOS does not let one app see or tap another app, so Ferry controls Android phones only.

### 1. On your phone (Android 11 or newer)

Download **`ferry-android.apk`** on the phone and open it. Android asks whether your browser or file manager may install apps: allow it for this file.

- **Samsung: "Unknown app blocked" by Auto Blocker?** Go to *Settings > Security and privacy > Auto Blocker*, switch it off, install Ferry, then switch it back on. Ferry keeps working.
- **Chrome says the file may be harmful?** Chrome says that about every app that isn't from the Play Store. Tap *Download anyway*.
- **Android 13+: the Accessibility switch is greyed out ("Restricted setting")?** Open Ferry's *App info*, tap ⋮ at the top right, then *Allow restricted settings*. The Ferry app shows a button for this.

Or from a computer with `adb`:

```bash
adb install ferry-android.apk
```

### 2. On your computer

<details open>
<summary><b>🪟 Windows</b> (10 and 11)</summary>

Open **PowerShell** (Start menu, type *PowerShell*) and paste:

```powershell
irm https://raw.githubusercontent.com/Vecnasurvivor/ferry/main/install.ps1 | iex
```

Ferry opens and is in your Start menu. Run the same line again to update; remove it from *Settings > Apps* like any app.

- **Firewall**: when Windows asks, allow Ferry on *Private networks*. The phone connects to your computer over Wi-Fi.
- Rather click than paste? Download [**Ferry-Setup.exe**](https://github.com/Vecnasurvivor/ferry/releases/latest/download/Ferry-Setup.exe) and open it. Windows may say *"Windows protected your PC"*: click *More info*, then *Run anyway* (Ferry isn't signed with a paid certificate yet). A [zip](https://github.com/Vecnasurvivor/ferry/releases/latest/download/ferry-windows-x86_64.zip) with no installer is there too.

</details>

<details open>
<summary><b>🐧 Linux</b> (x86_64, no root needed)</summary>

```bash
curl -fsSL https://raw.githubusercontent.com/Vecnasurvivor/ferry/main/install.sh | sh
```

Ferry is now in your app menu. Run it again to update. To remove it: `sh ~/.local/share/ferry-app/install-linux.sh --uninstall`.

</details>

**USB cable (optional, about 50 fps):** turn on *USB debugging* on the phone (*Settings > About phone*, tap *Build number* 7 times, then *Developer options > USB debugging*) and plug it in. Ferry brings its own adb, nothing else to install. Some Windows PCs need the phone maker's USB driver.

### 3. Connect them (once)

1. Open Ferry on the phone and follow its cards: turn on **Ferry** under *Accessibility*, then allow what you want to use (screen sharing, photos, texts and calls).
2. On the computer, click **Pair a phone**.
3. On the phone, tap **Scan QR code**, point it at the screen, and tap **Allow**.

Done. From now on they find each other by themselves whenever both are on the same Wi-Fi.

## Let AI agents use your phone

Open the **Agents** tab and click **Connect Claude Code**, or add it yourself:

```bash
# Linux
claude mcp add ferry -- ~/.local/share/ferry-app/ferry
codex mcp add ferry -- ~/.local/share/ferry-app/ferry
```

```powershell
# Windows
claude mcp add ferry -- "$env:LOCALAPPDATA\Ferry\ferry.exe"
```

Any other MCP client: **Copy settings for another agent** in the same tab gives you the JSON.

Then just ask:

> *"Open my messages and tell me who texted me today."*<br>
> *"Find the cheapest flight to Lisbon in the airline app, but don't book anything."*<br>
> *"Turn on Do Not Disturb until 8 am."*

**Tools the agent gets:**

| Look | Act | Texts and calls | This computer (off by default, Linux) |
|---|---|---|---|
| `phone_screenshot` `phone_ui` `phone_wait` `phone_idle` `phone_devices` | `phone_tap` `phone_swipe` `phone_long_press` `phone_drag` `phone_type` `phone_key` `phone_open_app` `phone_repeat_tap` | `phone_messages` `phone_send_message` `phone_calls` `phone_call` `phone_answer_call` `phone_hang_up` | `computer_screenshot` `computer_click` `computer_move` `computer_scroll` `computer_type` `computer_key` |

**What keeps it safe:**

- **The phone has the last word.** Pause, read-only and the protected-app block are enforced on the phone itself, so a misbehaving computer can't get around them.
- **Allow, Ask or Block per action.** Sending a text or placing a call asks you first by default, and shows you the whole message.
- **Protected apps.** Banking, wallet, payment and password-manager apps are never shown to agents.
- **Agents don't count as you.** For two seconds after an agent acts on your computer, Ferry ignores clicks on its own approval buttons, so an agent can't approve itself.
- **Everything is logged** in `actions.log` and shown live in Activity, with an outline round whatever the agent is about to touch.

Read [SECURITY.md](SECURITY.md) before you leave an agent alone with your phone.

## How it works

```mermaid
flowchart LR
    A["AI agent<br/>(any MCP client)"] -- "MCP (stdio)" --> M["ferry<br/>MCP server"]
    M -- "localhost + token" --> D["Ferry desktop app"]
    D <== "encrypted link<br/>Wi-Fi, or tunnel when away" ==> P["Ferry phone app"]
    P --> S["Screen, input, texts,<br/>calls, photos, files"]
    style P fill:#1463F3,color:#fff,stroke:#1463F3
    style D fill:#11151C,color:#fff,stroke:#11151C
```

- **The link** is a direct connection between phone and computer, encrypted and authenticated with ChaCha20-Poly1305. The key comes from the QR code, never from something typed or sent over the air. Details: [link and pairing](docs/link-and-pairing.md).
- **Video** is H.264 from Android's own screen recorder, decoded on the computer with OpenH264. With a USB cable Ferry uses scrcpy's server instead, at about 50 fps.
- **Touch and typing** go through Ferry's Accessibility service on the phone, the same way screen readers work. No root.
- **Away from home**, the link runs through an [iroh](https://iroh.computer) tunnel: end-to-end encrypted, direct when possible, relayed when not.

More: [architecture](docs/architecture.md) · [MCP server](docs/mcp.md) · [Android app](docs/android-app.md) · [screen control](docs/screen-control.md).

## What works where

| | Linux | Windows | Notes |
|---|:---:|:---:|---|
| Mirror and control over Wi-Fi | ✅ | 🧪 | |
| Texts, calls, photos, files, clipboard, notifications | ✅ | 🧪 | |
| AI agents on the phone (MCP) | ✅ | 🧪 | |
| Anywhere (over mobile data) | 🧪 | 🧪 | beta |
| USB cable mode (about 50 fps) | ✅ | 🧪 | adb and scrcpy's server come with Ferry |
| Call sound on the computer (Bluetooth) | 🧪 | — | |
| Agents using the computer itself | ✅ | 🧪 | Linux needs uinput |

🧪 = built, being tested. The Windows build is brand new: if you try it, [tell me how it went](https://github.com/Vecnasurvivor/ferry/issues).

## Build from source

You need Rust (stable) and, for the phone app, JDK 17 and the Android SDK.

```bash
git clone https://github.com/Vecnasurvivor/ferry && cd ferry
(cd engine && cargo build --release)     # the `ferry` MCP server
(cd desktop && cargo build --release)    # the desktop app
(cd android && ./gradlew assembleDebug)  # the phone app
sh desktop/package.sh                    # Linux: makes dist/ferry-linux-x86_64.run
```

Tests: `cd engine && cargo test`. Settings, environment variables and the command line (`ferry agent add`, `ferry daemon`) are in [docs/mcp.md](docs/mcp.md).

## Roadmap

- [x] Mirror and control, QR pairing, USB mode
- [x] AI agents over MCP, with rules and approvals on the phone
- [x] Photos, files, clipboard, notifications
- [x] Texts and calls from the computer
- [x] Windows build
- [ ] Anywhere through a relay you host yourself
- [ ] Control your computer from your phone
- [ ] Call sound and computer control on Windows
- [ ] macOS
- [ ] Signed builds, Play Store and F-Droid

## FAQ

<details>
<summary><b>Does my screen go through a server?</b></summary>

No. On the same Wi-Fi, phone and computer talk directly. Away from home the tunnel is end-to-end encrypted: if it ever has to relay, the relay only sees encrypted bytes.
</details>

<details>
<summary><b>Does it need root?</b></summary>

No. Ferry uses Android's Accessibility service for touch and typing, and Android's own screen recording for video.
</details>

<details>
<summary><b>Why does Android warn me when I install it?</b></summary>

The APK comes from GitHub, not the Play Store, and test builds are signed with a development key. Store releases are on the roadmap.
</details>

<details>
<summary><b>Can an agent read my bank app or my one-time codes?</b></summary>

Protected apps (banking, wallets, payments, password managers) are never shown to agents, and notifications are never passed to agents at all. The block works by app name, so think seatbelt, not vault: read [SECURITY.md](SECURITY.md).
</details>

<details>
<summary><b>Which phones does it work on?</b></summary>

Android 11 or newer. It runs every day on a Xiaomi phone; other brands should work, and reports are very welcome.
</details>

## Contributing

Ferry is young and built by one person, so bug reports are gold. Open an [issue](https://github.com/Vecnasurvivor/ferry/issues/new/choose) with your phone model, Android version and computer system. Pull requests welcome: keep them small, keep the code simple, and run `cargo test` in `engine/`.

## Credits

Ferry stands on the shoulders of [scrcpy](https://github.com/Genymobile/scrcpy) (its server runs the USB mode), [iroh](https://github.com/n0-computer/iroh), [OpenH264](https://github.com/cisco/openh264) and [egui](https://github.com/emilk/egui), with ideas from [escrcpy](https://github.com/viarotel-org/escrcpy), [QtScrcpy](https://github.com/barry-ran/QtScrcpy), [LocalSend](https://github.com/localsend/localsend), [KDE Connect](https://kdeconnect.kde.org), [Android-MCP](https://github.com/CursorTouch/Android-MCP) and [android-mcp-server](https://github.com/minhalvp/android-mcp-server). Full list and licences: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## License

[MIT](LICENSE) © 2026 Minh and Ferry contributors. Use it, change it, ship it.

<div align="center"><sub>If Ferry saved you from hunting for a USB cable, a ⭐ helps other people find it.</sub></div>
