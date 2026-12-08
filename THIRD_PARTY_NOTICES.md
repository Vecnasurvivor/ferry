# Third-party notices

Ferry is MIT-licensed (see `LICENSE`). It stands on the work of others. This file lists what Ferry uses or learns from, and under which licence.

## Used at run time

| Project | What Ferry does with it | Licence |
|---|---|---|
| [scrcpy](https://github.com/Genymobile/scrcpy) by Genymobile | The USB video path runs scrcpy's **server jar, version 1.25**, on the phone and speaks its control protocol. The Linux installer and the Windows zip ship the unmodified file as `scrcpy-server` (checked against a pinned SHA-256 in `desktop/fetch-extras.sh`). Copyright (C) 2018 Genymobile, Copyright (C) 2018-2022 Romain Vimont. | Apache-2.0 |
| [Android platform-tools](https://developer.android.com/tools/releases/platform-tools) (`adb`) by Google | Talks to the phone over the USB cable. The Linux installer and the Windows zip ship the unmodified `adb` program (and on Windows its two DLLs), version 37.0.3, with Google's notices as `adb-NOTICE.txt`. If you already have `adb` on your PATH, Ferry uses yours instead. | Apache-2.0 and others (see `adb-NOTICE.txt`) |
| [OpenH264](https://github.com/cisco/openh264) by Cisco | Decodes the phone's H.264 video inside the desktop app (built from source through the `openh264` crate). | BSD-2-Clause |
| [FFmpeg](https://ffmpeg.org) | The desktop app starts your installed `ffmpeg` program to save screen recordings. It is not linked into Ferry and not shipped with it. | LGPL-2.1+ / GPL-2+ (depends on your build) |
| [ZXing](https://github.com/zxing/zxing) and [zxing-android-embedded](https://github.com/journeyapps/zxing-android-embedded) | QR scanning in the Android app, with no Google Play Services needed. | Apache-2.0 |
| [egui / eframe](https://github.com/emilk/egui) | The desktop window. | MIT or Apache-2.0 |
| [qrcode](https://crates.io/crates/qrcode), [if-addrs](https://crates.io/crates/if-addrs), [image](https://crates.io/crates/image), [serde_json](https://crates.io/crates/serde_json), [base64](https://crates.io/crates/base64), [getrandom](https://crates.io/crates/getrandom) | Rust crates used by the engine and desktop app. | MIT and/or Apache-2.0 (BSD for if-addrs; see each crate) |
| [RustCrypto](https://github.com/RustCrypto): `chacha20poly1305`, `hmac`, `sha2` | Encryption and key derivation for the phone-computer link. | MIT or Apache-2.0 |
| [Inter](https://rsms.me/inter/) | The desktop app's typeface, bundled as `desktop/assets/fonts/Inter-Variable.ttf`. Copyright (c) The Inter Project Authors. | SIL Open Font License 1.1 (https://openfontlicense.org) |
| [Lucide](https://lucide.dev) icon shapes | The line icons in the desktop app (drawn in `desktop/src/icons.rs`) and the Android app (`res/drawable/ic_*.xml`) follow Lucide's shapes. Copyright (c) Lucide Contributors. | ISC |
| Inter in the Android app | `android/app/src/main/assets/fonts/Inter.ttf`, the same Inter file as on the desktop. | SIL OFL 1.1 |
| Ferry brand pack | Logo, desktop icon and Android launcher resources in `design/brand/` and `desktop/assets/`, supplied by Minh for this project. | Part of Ferry (MIT) |

## Ideas and inspiration (no code copied)

These projects showed what a good version of each part looks like. Ferry does not contain their code.

- [escrcpy](https://github.com/viarotel-org/escrcpy) and [QtScrcpy](https://github.com/barry-ran/QtScrcpy): desktop front ends for scrcpy, for the shape of a friendly phone-mirroring app.
- [LocalSend](https://github.com/localsend/localsend) and [KDE Connect](https://kdeconnect.kde.org): pairing a phone to a computer on the same network, and sharing clipboard and files.
- [Android-MCP](https://github.com/CursorTouch/Android-MCP) and [android-mcp-server](https://github.com/minhalvp/android-mcp-server): MCP servers that let AI agents drive an Android phone.

If we copy code from a project one day, we keep its licence and credit it here. If we missed crediting you, please open an issue.

## Still to do

- Add the full text of the SIL Open Font License next to the Inter font file (`desktop/assets/fonts/`).
- The desktop app shows codes in egui's built-in monospace font. The design board asks for JetBrains Mono (also OFL); it is not bundled yet.
