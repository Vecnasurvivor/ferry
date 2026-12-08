# Ferry technical documentation

Ferry lets you see and control your Android phone from your computer, and lets AI agents (Claude Code, Codex) use the same phone through MCP, with guards in front of them.


## The five documents

| Document | What it answers |
|---|---|
| [Architecture](architecture.md) | What the parts are, how they talk, where state lives, where the guards sit |
| [MCP server](mcp.md) | The tools, the protocol, routing, safety checks, how to add a tool |
| [Android app](android-app.md) | The companion app: services, permissions, rules, approvals, building |
| [Screen control](screen-control.md) | How pictures come off the phone and how input goes back, today |
| [Link and pairing](link-and-pairing.md) | The encrypted wire format, frame types, pairing and reconnecting |

## The parts at a glance

| Folder | Language | Produces |
|---|---|---|
| `engine/` | Rust | `ferry` library and the `ferry` program (MCP server over stdio) |
| `desktop/` | Rust (egui) | `ferry-desktop`, the window you use |
| `android/` | Kotlin | The Ferry app (`com.ferry.app`), Android 11 or later |
| `design/` | HTML, SVG | Design board and brand pack |

## Build and run

Needed on the computer: Rust, `adb`, `ffmpeg` 5.1 or later, and scrcpy **1.25** (only its server file, for the USB path). Optional: `pacat` (phone sound), `notify-send` (approval pop-ups), `python3` with PyGObject (the "Choose files" dialog).

```bash
cd engine && cargo test && cargo build --release
```

```bash
cd desktop && cargo run --release
```

```bash
cd android && ./gradlew :app:assembleDebug
```

The APK lands in `android/app/build/outputs/apk/debug/app-debug.apk`.

Linux is the platform in use. CI is set up to build and test the engine on Linux and Windows. The desktop app on Windows has not been verified, and sound, approval notifications and the file chooser are Linux-only.

## Status

From the project notes of 2026-11-23. The engine's 35 tests pass. Nothing was re-checked on a phone.

| Area | State |
|---|---|
| USB mirroring and control | Verified on a Redmi Note 9S (about 44 to 54 fps) |
| Pairing, Direct (Wi-Fi) video, typing, dragging | Verified on the phone (50 to 62 fps, 16 ms click to picture) |
| Pairing when the computer's firewall blocks the phone | Verified with a pairing link; the camera scan of this path was not seen working |
| Agents over the encrypted link | Verified: tool calls, Files = Block, Notifications = Ask approved on the phone |
| File transfer and clipboard | Verified both ways |
| Auto-deny after 30 s, answering from the computer, Pause all and Read-only on the phone | Built, not yet checked |
| Agent tab drawing, outline position on USB | Built, not yet checked |
| Fullscreen button bar, Enter to send, pop-out window, drag and drop, "Get from phone" | Built, not yet seen working |
| Stop bar over other apps, protected-app refusal | Built, not yet tried on the phone |
| Sound | Built; not recorded as verified |
| Rotate over Wi-Fi | Not built (USB only) |
| Finished Android UI (Welcome, Setup screens) | Not built |
| Use from anywhere through a self-hosted relay | Not built |

## Safety in one paragraph

An agent with Ferry can see and touch your phone much as you can. The guards (sensitive-app block, read-only, kill switch, per-action rules) match on package and button names. They stop honest mistakes. They are **not** a security boundary against a determined agent or a hostile program on your computer. See [Architecture: trust boundaries](architecture.md#trust-boundaries) and [`SECURITY.md`](../SECURITY.md).
