# Android companion app

Package `com.ferry.app`, Kotlin, no UI framework (views are built in code). `minSdk` 30 (Android 11, needed for Accessibility screenshots), `targetSdk` 34. The one third-party library is `zxing-android-embedded` for QR scanning, which needs no Google Play Services.

## Source files

All in `android/app/src/main/java/com/ferry/app/`.

| File | Role |
|---|---|
| `FerryService.kt` | Accessibility service: reads the screen, taps, types, enforces guards, draws the Stop bar |
| `ScreenShareService.kt` | MediaProjection video and sound |
| `ListenerService.kt` | Foreground service that keeps the app alive |
| `Session.kt` | Connection to one computer: pairing, reconnecting, command dispatch |
| `Link.kt` | Encrypted wire format (mirrors `engine/src/link.rs`) |
| `Agents.kt` | Per-action rules, approvals, activity log, notification with Stop |
| `Safety.kt` | Sensitive-app list, settings store, paired computers |
| `Transfers.kt`, `ClipActivity.kt` | Files and clipboard |
| `MainActivity.kt` | Tabs: Home, Share, Permissions, Activity |
| `ScanActivity.kt`, `CodeActivity.kt`, `AllowActivity.kt` | Pairing screens |
| `ApproveActivity.kt` | "Claude Code asks…" sheet |
| `Ui.kt` | Shared view helpers |

## Services

**Accessibility service.** Provides input and screen reading. You turn it on in Android settings; the app cannot do that itself. On connect it starts the listener on port 8768 and the keep-alive service.

**Screen sharing.** A `mediaProjection` foreground service. It needs Android's capture consent. The app asks only while its main screen is open and a computer is connected, so a reconnect in the background does not prompt. A share that is still running resumes by itself on reconnect. Before the consent, the app asks for the microphone permission, used only to capture app sound; without it the picture still works.

**Listener.** A `specialUse` foreground service with a quiet "Ferry is ready" notification. Some phone makers close background apps, so the Home tab also offers the battery and Autostart settings.

## Permissions

| Permission | Why |
|---|---|
| Accessibility service | Taps, typing, reading the screen, screenshots, Stop bar overlay |
| Screen capture consent | Live video |
| `CAMERA` | Scanning the QR code |
| `RECORD_AUDIO` | Capturing app sound |
| `INTERNET`, `WAKE_LOCK` | The link |
| `POST_NOTIFICATIONS`, `USE_FULL_SCREEN_INTENT` | Approvals and status |
| `FOREGROUND_SERVICE` and its types | The two foreground services |

## Commands from the computer

`Session` receives `CMD` frames such as `{"id":7,"op":"tap","x":100,"y":200,"who":"you"}`.

- With `"who":"you"`: a person at the computer. Guards are skipped.
- Without it: an agent. Every guard applies.

The two run on **separate single-thread executors**, so an approval that waits 30 s never blocks your own taps.

| `op` | Action |
|---|---|
| `down`, `move`, `up` | Live finger (no reply) |
| `tap`, `swipe` | Gestures |
| `type`, `edit` | Text and editing keys |
| `key`, `open` | System keys, launch an app |
| `ui`, `screenshot`, `foreground` | Read the screen |
| `set` | Change a rule (accepted only with `"who":"you"`) |

## Guards for agents

`FerryService.check` runs in this order:

1. **Pause all.**
2. **Read-only.**
3. **Protected app**: any app you tick under Protected apps. Apps whose package name looks like banking, wallet or passwords start ticked. The phone enforces your choice; the computer also still refuses name matches unless listed in its own `allow.txt`, and the adb path does not know your ticks.
4. **Rule per category:** Allow, Ask or Block.

HOME, BACK and APP_SWITCH stop after step 2: leaving an app is allowed even from a sensitive one.

| Category | Default | Applies when |
|---|---|---|
| Read the screen | Allow | `ui`, `screenshot` |
| Tap, swipe and type | Allow | Any action |
| Read notifications | Ask | Notification shade opened, or read while System UI is on screen |
| Send messages and calls | Ask | Tap on a button labelled Send, Call, Dial, Post or Reply; Enter in a chat or dialer app |
| Files and photos | Block | Gallery, photos, documents or file-manager apps |

The categories are detected by package and button names, so they are best effort. The sensitive list in `Safety.kt` must be kept in step with `engine/src/guard.rs`.

Password fields are listed as `(password field, hidden)` and typing into them is refused for agents and for you.

## Approvals

For an "Ask" rule the phone opens `ApproveActivity`, posts a high-priority notification and sends an `ask` event to the computer. The first answer from either side wins. **No answer within 30 s means no.** Some phones block opening a screen from the background; the notification and the desktop card are the fallbacks.

## Stopping an agent

- The **Stop bar** drawn over other apps by the Accessibility service (no "Display over other apps" permission needed).
- The **Stop** button in the "is acting" notification.
- The Live card, "Allow agents to act" on Home, or "Pause all agents" in Permissions.

Stop switches on Pause all and denies any waiting approval. Agents stay blocked until you switch it off.

## Protected apps

Ferry never turns its own Accessibility service off. While a protected app is in front (or something covers the screen so Ferry cannot see what is under it):

- every agent read and action is refused with `protected_application_active`;
- no video or sound leaves the phone, and remote input from the computer is refused, except Home, Back, Apps, volume, lock and power;
- the phone tells the computer (`EVENT {"e":"protected"}`), which says so on screen and in `phone_devices`.

Limits: a few frames can leave in the instant before Android reports the new window (the desktop throws its picture away when told, so it does not freeze on them); the recent-apps screen shows previews; with the service switched off nothing is paused; over USB the desktop hides the scrcpy picture but the phone keeps sending it. A bank can still see that an Accessibility service is enabled and refuse to run. "Turn control off for now" on the Home tab switches the service off by your choice.

## Files and clipboard

Received files go to `Downloads/Ferry` through MediaStore, with no storage permission. Both sides check length and SHA-256. The limit is 2 GB. "Accept files automatically" is on by default.

Android 10 and later lets only the app in front read the clipboard, so a request from the computer briefly opens `ClipActivity`. If the phone blocks that, a notification asks you to tap.

## Build and install

```bash
cd android && ./gradlew :app:assembleDebug
```

```bash
adb install -r android/app/build/outputs/apk/debug/app-debug.apk
```

Gradle 8.7, Android Gradle plugin 8.5.2, Kotlin 1.9.24, Java 17, `compileSdk` 34.

### Xiaomi (MIUI) notes

- `INSTALL_FAILED_USER_RESTRICTED`: enable "Install via USB" and accept the prompt on the phone.
- After a reinstall or force-stop the Accessibility service must be enabled again.
- Approval screens may need "Display pop-up windows while running in the background".

## Known gaps

- The Welcome and Setup screens from the design board are not built.
- The Stop bar, the protected-app refusal and the direct link into Accessibility settings have not been tried on a phone.
- There are no automated tests for the Kotlin code.
