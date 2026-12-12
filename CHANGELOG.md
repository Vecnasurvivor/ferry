# Changelog

## 0.3.1 (2026-12-13): safer, sharper pairing, Enter sends

- **Security**: updated the JSON library (three advisories, one a crash on hostile input). APK now also uses v3 signing.
- **Pairing**: smaller, sharper QR code that scans more easily, QR-only scanner, firewall fix button, Play Protect hint.
- **Enter sends** when typing to the phone and in "Send to phone"; Shift+Enter makes a new line.
- **Checksums**: `SHA256SUMS` is published with each release so you can check your download.
- Ferry controls Android phones only; iPhone is not possible.

## 0.3.0 (2026-12-08): Windows catches up, and a website

- **Website**: [getferry.vercel.app](https://getferry.vercel.app), with separate Windows, Android and Linux downloads.
- **Agents can use a Windows computer** (Agents tab, off by default): screenshots of the main screen, mouse and keyboard, tested on Windows in CI.
- **The phone app offers the computer app**: with no computer paired yet, it shows the website and a button to send yourself the link.

## 0.2.2 (2026-12-08)

- The *Anywhere* switch on the pairing screen works now: it explains that Anywhere turns on by itself once a phone is paired on the same Wi-Fi.

## 0.2.1 (2026-12-08): a real Windows installer

- **Ferry-Setup.exe**: double-click to install on Windows, with Start menu, optional desktop icon, and Uninstall in *Settings > Apps*. No admin needed.
- **The computer app offers the phone app**: while no phone is paired, it shows a QR code to download the phone app, and an *Install over USB* button.

## 0.2.0 (2026-12-08): easier installs

- **Phone app is now signed** with Ferry's own release key. If you have 0.1.0, uninstall it once and install this one; updates go on top after that.
- **Install help on the phone**: Samsung's Auto Blocker, Chrome's download warning, and Android 13's "Restricted setting" for Accessibility are explained in the README, and the app has an *Open App info* button for the last one.
- **One-line install** on Windows (PowerShell) and Linux (curl). Windows gets a Start menu entry and an Uninstall button in *Settings > Apps*.
- **USB cable mode on Windows** (being tested): Ferry ships its own adb and scrcpy server, and decodes the video itself, so nothing else needs installing. It uses your own adb if you already have one.

## 0.1.0 (2026-12-08): first test release

The first version other people can install. Built over a few weeks and used every day on one phone before going out.

**Your phone on your computer**
- Live mirror over Wi-Fi with no cable: click to tap, scroll, type with your keyboard, Back / Home / Recents / volume / power / rotate / screenshot.
- Pop-out window and fullscreen.
- USB mode through scrcpy's server, about 50 fps (Linux).
- Pair once with a QR code, or with a 16-character code; reconnects by itself after that.
- Anywhere (beta): reach the phone over mobile data through an end-to-end encrypted iroh tunnel.

**Everyday things**
- Texts: conversation list, threads by day, reply from the computer.
- Calls: history, dial pad, a ringing pop-up with Answer and Decline.
- Call sound on the computer over Bluetooth (Linux, beta).
- Photos: browse and save.
- Files: drop files on the window to send them, received files go to Downloads/Ferry.
- Clipboard both ways, notifications with reply and dismiss.
- Record a lesson: a screen recording that shows agents how to do something.

**AI agents**
- MCP server with 28 tools for the phone, texts, calls and (opt-in, Linux) the computer itself.
- Allow / Ask / Block rules per kind of action, approvals on the phone or computer, Pause all, read-only, kill switch.
- Protected apps (banking, wallets, payments, password managers) are never shown to agents.
- Registered agents with their own tokens and scopes (`ferry agent add`).
- Fast repeat tapping run by the phone itself (`phone_repeat_tap`).
- Activity tab with outlines of what an agent is about to touch; every action in `actions.log`.

**Platforms**
- Linux installer (no root), Windows zip (new, not yet tried widely), Android 11+ APK.
