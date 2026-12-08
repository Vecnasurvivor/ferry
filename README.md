# Ferry

**See and control your Android phone from your computer: like scrcpy, but with no cable, and like AnyDesk, but open and private. AI agents (Claude Code, Codex) can use the same phone as a second layer, through MCP.**

> **Status: early test release.** Built and used daily on one phone (Android 11, Redmi Note 9S) and one Linux laptop. Works: mirroring and control over Wi-Fi or USB, QR pairing, photos, files, clipboard, texts and calls from the computer, agents over MCP with approvals on the phone. Not yet tried by anyone else: that is what this release is for. Linux and Windows (no macOS build yet).

## Try it (testers)

You need a Linux or Windows computer (x86_64) and an Android phone (Android 11 or newer), on the same Wi-Fi.

1. From the [latest release](../../releases/latest), download `ferry-android.apk` and the computer app: `ferry-linux-x86_64.run` or `ferry-windows-x86_64.zip`.
2. **Linux:** `sh ferry-linux-x86_64.run` (installs for your user only, no root; `--uninstall` removes it), then open **Ferry** from your app menu. **Windows:** unzip, run `ferry-desktop.exe` (on "Windows protected your PC" choose More info, Run anyway: the test build is not signed), and allow it on private networks when the firewall asks.
3. **Phone:** copy the APK over and open it. Android will warn about installing apps from outside the Play Store: allow it for this one file. The APK is a test build, not signed for the Play Store.
4. Open Ferry on the phone and follow its cards: turn on **Ferry** under Accessibility, allow screen sharing, and the other permissions you want (photos, messages and calls are optional).
5. On the laptop choose **Pair a phone**, scan the QR code with the Ferry app, and tap **Allow** on the phone. Next time it reconnects by itself.

**Please report** what broke, with your phone model and Android version, and your Linux distribution, in [Issues](../../issues). Logs: `~/.config/ferry/activity.log` (Linux) or `%APPDATA%\ferry\activity.log` (Windows).

**Technical documentation:** [docs/](docs/README.md) covers architecture, the MCP server, the Android app, screen control, and the link and pairing.

## Install on Linux without root

`sh desktop/package.sh` (after building) makes `dist/ferry-linux-x86_64.run`. Run it with `sh`; it installs for your user only, and `--uninstall` removes it. It also copies the Android APK to `dist/`.

## What is in this repo

| Folder | What it is |
|---|---|
| `engine/` | Rust library and the `ferry` program: the MCP server (stdio), the safety guards, the encrypted phone link and pairing. |
| `desktop/` | The desktop app (Rust, egui): your phone and its notifications on the left, Photos, Files, Agents and Activity tabs, QR pairing, Back / Home / Apps / Screenshot / Rotate / Volume / Power. |
| `android/` | The Android app (Kotlin): Accessibility service for taps and typing, MediaProjection screen sharing, QR scanner, "Allow this computer?" screen. |
| `design/ferry-board/` | The design board (screens and design system). |

## How the phone gets connected

1. **USB.** If `adb` sees your phone, Ferry uses scrcpy's server on the phone: about 50 fps, instant touch.
2. **Direct (no cable).** Open Ferry on the computer, choose **Pair a phone**, scan the QR code with the Ferry app, tap **Allow** on the phone. The phone dials out to the computer. Next time it reconnects by itself.
3. **Code instead of QR.** The phone shows its address and a 16-character code; type both on the computer.

Every message between phone and computer is encrypted and authenticated (ChaCha20-Poly1305, keys derived from a secret that comes from the QR code, never from something you type). Details are in the header of [`engine/src/link.rs`](engine/src/link.rs). The phone keeps the last word: pause, read-only and sensitive-app guards are enforced on the phone.

## Quick start

You need Rust, `adb`, `ffmpeg` and scrcpy 1.25 (its server file, `/usr/share/scrcpy/scrcpy-server`) on the computer.

```bash
# the MCP server and the engine tests
cd engine && cargo test && cargo build --release

# the desktop app
cd ../desktop && cargo run --release

# the Android app (debug APK)
cd ../android && ./gradlew :app:assembleDebug
```

Install the APK, turn on **Ferry** in Accessibility settings, then pair from the desktop app.

### Use it from an AI agent (MCP)

```bash
claude mcp add ferry -- /path/to/engine/target/release/ferry
codex mcp add ferry -- /path/to/engine/target/release/ferry
```

Tools include `phone_screenshot`, `phone_ui`, `phone_tap`, `phone_swipe`, `phone_type`, `phone_key`, `phone_open_app`, `phone_messages`, `phone_send_message`, `phone_calls`, `phone_call`, and `computer_*` (screenshot, click, type on this Linux computer, off until you switch it on in the Agents tab). When the Ferry desktop app is running, the MCP talks to it on `127.0.0.1` (a token in `agent.json`, readable only by you) and the app passes every action to the phone over the encrypted link, as an agent: the phone applies Pause, Read-only, the sensitive-app block and your per-action rules (Allow, Ask or Block) to it. The Agent tab shows what agents do, with an outline round what they are about to touch. With no link, agent calls are refused; Ferry does not switch to `adb` by itself. `FERRY_BACKEND=adb` opts in to adb, where only the computer-side guards apply.

Settings (environment, or files in `~/.config/ferry`):

- `FERRY_READONLY=1` or a file `READONLY`: agents can look but not touch.
- `FERRY_ALLOW=com.example.app` or `allow.txt`: apps exempt from the sensitive-app block when using ADB. Over the Ferry link your choices under Protected apps on the phone decide.
- A file `STOP`: kill switch.
- `FERRY_HOME`, `FERRY_BACKEND=adb`, `FERRY_SCRCPY_SERVER`. The old `DROIDHAND_*` names still work.

## Safety

AI agents can see everything on your screen. Ferry blocks banking, wallet and password-manager style apps for agents, offers read-only mode and a kill switch, and logs every action (`actions.log`). These guards match package names: a seatbelt, not a vault. Read [SECURITY.md](SECURITY.md).

A cloud MCP would see your screens. Ferry's default path is local and end-to-end encrypted. A relay for "from anywhere" is planned as something **you host yourself** (your own Cloudflare account).

## Roadmap

1. **Built:** mirroring and control, QR pairing, USB path, agents over MCP with approvals on the phone, files, photos, clipboard, texts and calls.
2. **Built, being tested:** use from anywhere over an encrypted tunnel, call sound on the computer over Bluetooth, agents using the Linux computer.
3. **Next:** a relay you host yourself, the phone showing and controlling the computer, call sound and computer control on Windows.

## Credits

Ferry is built with, and inspired by, a lot of good open-source work: [scrcpy](https://github.com/Genymobile/scrcpy) (its server jar 1.25 runs the USB path), [escrcpy](https://github.com/viarotel-org/escrcpy), [QtScrcpy](https://github.com/barry-ran/QtScrcpy), [LocalSend](https://github.com/localsend/localsend), [KDE Connect](https://kdeconnect.kde.org), [Android-MCP](https://github.com/CursorTouch/Android-MCP), [android-mcp-server](https://github.com/minhalvp/android-mcp-server), [FFmpeg](https://ffmpeg.org). Full list and licences: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Licence

MIT. See [LICENSE](LICENSE).
