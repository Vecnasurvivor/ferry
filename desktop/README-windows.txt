Ferry for Windows (test build)

Easiest: in PowerShell run   irm https://raw.githubusercontent.com/Vecnasurvivor/ferry/main/install.ps1 | iex
It installs Ferry with a Start menu entry and an Uninstall button in Settings > Apps. Or by hand:

1. Unzip this folder somewhere you keep apps, for example Documents\Ferry. Keep all the files together.
2. Double-click ferry-desktop.exe.
   Windows may say "Windows protected your PC": click "More info", then "Run anyway". The test build is not signed.
3. When Windows Firewall asks, allow Ferry on Private networks. The phone connects to this computer over your Wi-Fi.
4. Install the Ferry app on your phone (ferry-android.apk from the same release), then choose "Pair a phone" and scan the QR code.

Works on Windows: seeing and controlling the phone over Wi-Fi or a USB cable, photos, files, clipboard, texts and calls, agents (Claude Code, Codex) through MCP.
USB cable: turn on USB debugging on the phone (Settings > About phone > tap Build number 7 times, then Developer options > USB debugging) and allow this computer when the phone asks. Some phones need their maker's USB driver.
Agents using the computer (Agents tab, off by default) are new on Windows: tell us how it goes.
Linux only for now: call sound on the computer, phone sound over the cable.

Problems: report them in the project's Issues on GitHub with your Windows version and phone model.
Logs: %APPDATA%\ferry\activity.log
