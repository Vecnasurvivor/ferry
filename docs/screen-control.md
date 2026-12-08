# Screen control: the current approach

There are two ways to carry **your** picture and input (USB and Direct) and two ways to carry an **agent's** actions (the phone app, or adb). No root is needed.

| Who | Path | Picture | Input |
|---|---|---|---|
| You | USB | scrcpy server 1.25 | scrcpy control socket |
| You | Direct (Wi-Fi) | MediaProjection | Accessibility service |
| Agent | Encrypted link | Accessibility screenshot or UI tree | Accessibility service |
| Agent | adb (`FERRY_BACKEND=adb` only) | `screencap` or `uiautomator dump` | `adb shell input` |

Agents never use the video stream or the scrcpy socket.

## Your picture

Both paths produce raw H.264, which an external `ffmpeg` process decodes to RGBA for the window ([`desktop/src/stream.rs`](../desktop/src/stream.rs)).

### USB

The desktop pushes the scrcpy server file to the phone, starts it with `app_process`, and forwards `localhost:27183`. Settings: long side up to 1280, 8 Mbit/s, up to 60 fps. The protocol changes between scrcpy versions, so Ferry is pinned to **1.25**. The server file comes from your scrcpy install or `FERRY_SCRCPY_SERVER`.

### Direct

`ScreenShareService` mirrors the display into the phone's hardware H.264 encoder: long side about 1280 (rounded to multiples of 16), 5 Mbit/s constant bit rate, 60 fps target, no B-frames.

Sharing starts only after you confirm Android's capture question, which appears while Ferry's main screen is open on the phone. A background reconnect does not ask; a share that is already running resumes by itself. If no video information arrives within 90 s, the desktop reports that the phone is not sharing its screen.

To keep delay low:

- A short send queue. When it fills, non-key frames are dropped until the next key frame, which is requested at once.
- A low-latency Wi-Fi lock while sharing.
- `ffmpeg -threads 1 -probesize 32 -analyzeduration 0 -fps_mode passthrough`. Do not add `-fflags nobuffer` or `-flags low_delay`: with this stream ffmpeg then decodes a single frame.

Sound is captured with AudioPlaybackCapture as 48 kHz stereo PCM and played with `pacat`. Calls and apps that forbid capture stay silent.

## Your input

| You do | USB | Direct |
|---|---|---|
| Click, drag | scrcpy touch events | `down`, `move`, `up`, at most one move every 12 ms |
| Mouse wheel | scrcpy scroll event | A swipe of a quarter screen |
| Back, Home, Apps, Volume, Power | Android key codes | `key` command (Power opens the power menu) |
| Type | Injected text; non-ASCII by clipboard paste | `type` through the field's set-text action |
| Backspace, Delete, arrows, Enter | Key codes | `edit` command |
| Rotate | Changes the system rotation setting | Not available yet |

**Live drag over Wi-Fi.** An Accessibility service draws one stroke at a time, so a drag is a chain of short strokes joined with `continueStroke`. Only the newest finger position is kept while a stroke is running.

**Enter** taps a visible Send button if there is one, else performs the keyboard's action, else types a new line. Shift+Enter is a new line. This is the Direct path; over USB both send the Enter key code.

## What agents see

**`phone_ui` (preferred).** The phone app walks the Accessibility tree and lists visible elements with a label and their centre point:

```
Wi-Fi [clickable] @ 262,1446
```

Over the link it also sends each element's rectangle. The desktop keeps those to outline the target of the next tap, and removes them before the agent sees the text.

**`phone_screenshot`.** A full-resolution PNG from `AccessibilityService.takeScreenshot`: about one per second, and protected screens are refused. This is separate from the MediaProjection video.

## What agents do

Taps and swipes are Accessibility gestures. Text goes into the focused field. Keys are Accessibility global actions or volume changes. Apps open with their launch intent.

Before a tap or swipe runs over the link, the desktop shows an orange outline for 0.7 s, so you can pause, stop or take over.

## Coordinates

| Space | Used by |
|---|---|
| Real screen pixels | Agent tools, phone commands |
| Video pixels | Your mouse on the desktop |

On Direct, the phone sends `VIDEO_INFO {vw, vh, sw, sh}` and the desktop scales mouse positions from video to screen size. The screen size includes the navigation bar; leaving it out made taps land too high. On USB, scrcpy takes video coordinates itself.

## Limits

- The Accessibility service must be on. Without it the phone can share its picture but cannot be controlled.
- Screen sharing needs your consent on the phone.
- Banking and other protected screens may be blank, refused, or may require Accessibility to be off.
- adb screenshots take about 0.4 s. For a live view only video is fast enough.
- adb input and USB mirroring need USB debugging (or wireless adb).
- Outline position on a USB session has not been checked on a device.
