# Everything Ferry can do

A walk through every feature: what it's for, how to use it, and where it stops. New to Ferry? Start with [Install](../README.md#install).

**Contents:** [Mirror and control](#mirror-and-control) · [Connecting](#connecting) · [Texts](#texts) · [Calls](#calls) · [Photos](#photos) · [Files and clipboard](#files-and-clipboard) · [Notifications](#notifications) · [AI agents](#ai-agents) · [Rules and approvals](#rules-and-approvals) · [Agents using your computer](#agents-using-your-computer) · [Lessons](#lessons) · [Activity and logs](#activity-and-logs)

---

## Mirror and control

Your phone's screen, live, in the Ferry window.

- **Open it:** click the phone on the left. It opens full width; use pop-out for a separate window or fullscreen for the whole screen.
- **Control it:** click to tap, click and drag to swipe, scroll wheel to scroll, type on your keyboard. Enter sends in chat apps (it presses the visible Send button); Shift+Enter makes a new line.
- **Buttons:** Back, Home, Recents, volume, power, rotate, and a screenshot that saves to `Pictures/Ferry`.
- **Sound:** over Wi-Fi, the phone's sound plays on the computer (Linux, PulseAudio or PipeWire; not yet on Windows).
- **Protected apps stay dark.** When a banking or password app is in front, the picture is held back.

The first time you open the screen, Android asks to allow screen sharing. Android requires that, and it's a one-time tap if you want (see [SECURITY.md](../SECURITY.md#smooth-video-without-asking-off-unless-you-allow-it)).

**Limits:** USB mode (about 50 fps) needs USB debugging on the phone; adb and scrcpy's server come with Ferry. Phone sound over the cable plays on Linux only for now. Over Wi-Fi, speed depends on your network.

## Connecting

| Way | When | How |
|---|---|---|
| **Same Wi-Fi** | at home, at the office | Pair once with the QR code. After that they find each other by themselves. |
| **Code instead of QR** | the camera won't scan | The phone shows its address and a 16-character code: type both on the computer. |
| **Anywhere** (beta) | you're out, the phone is at home, or the other way round | Switch the pairing screen to *Anywhere*. It goes through an end-to-end encrypted tunnel over any network. |
| **USB cable** | fastest picture, Linux | Plug in with USB debugging on; Ferry uses it automatically. |

Every connection is encrypted and authenticated. The secret comes from the QR code, never from anything typed or sent in the clear.

## Texts

**Messages** tab: your conversations on the left, with unread counts; the chat on the right, grouped by day. Type at the bottom and press send. Failed or still-sending messages are marked.

You need to allow *Messages and calls* once in the Ferry app on the phone.

## Calls

**Calls** tab: your call history (in, out, missed) and a dial pad for new calls.

When the phone rings, a pop-up appears on the computer with **Answer** and **Decline**, and **Hang up** during the call.

**Call sound on the computer** (Linux, beta): Ferry switches Bluetooth on and connects to your phone when a call starts, then lets go when it ends. Pair them once with *Set up call sound on this computer*. When you're away from the phone (Anywhere), the sound stays on the phone.

## Photos

**Photos** tab: your phone's pictures, newest first. Click one to see it big, save it to the computer, or (with *All files access* on the phone) move it to the phone's trash.

## Files and clipboard

- **To the phone:** drop files onto the Ferry window, or use *Choose files*. They land in `Downloads/Ferry` on the phone.
- **From the phone:** share any file to *Ferry* from the phone's share menu. It lands in `Downloads/Ferry` on the computer.
- Both sides check the size and SHA-256 of every file. Up to 2 GB per file.
- **Clipboard:** copy text on one, paste on the other.

## Notifications

Your phone's notifications appear in the left column of the Ferry window and as pop-ups on the computer. Reply to messages or dismiss notifications from there.

Notifications from protected apps, and those marked secret, stay on the phone. Agents never see notifications.

## AI agents

Ferry is an [MCP](https://modelcontextprotocol.io) server. Any MCP client can use it, such as Claude Code, Codex or Cursor.

**Connect:** Agents tab → *Connect Claude Code*, or *Copy settings for another agent* for the JSON. By hand:

```bash
claude mcp add ferry -- ~/.local/share/ferry-app/ferry          # Linux
claude mcp add ferry -- "%LOCALAPPDATA%\Ferry\ferry.exe"        # Windows
```

Keep the Ferry app open: the agent reaches your phone through it.

**What an agent can do:**

| Tool | What it does |
|---|---|
| `phone_screenshot` | A picture of the screen |
| `phone_ui` | Everything on screen as text, with tap coordinates (cheaper and more exact than a picture) |
| `phone_wait` | Wait until the screen settles, or until some text appears |
| `phone_tap` `phone_long_press` `phone_swipe` `phone_drag` | Touch |
| `phone_type` `phone_key` | Type text in any language, press Home, Back, Enter… |
| `phone_open_app` | Open an app by package name |
| `phone_repeat_tap` `phone_repeat_stop` | Tap one spot again and again, fast, run by the phone itself |
| `phone_idle` | How long since *you* last touched the phone, so an agent can wait for you to finish |
| `phone_messages` `phone_send_message` | Read and send texts |
| `phone_calls` `phone_call` `phone_answer_call` `phone_hang_up` | Call history and calls |
| `phone_lessons` | The lessons you recorded for agents |
| `computer_*` | This computer: see, click, scroll, type (off until you switch it on) |

Every action answers with what the screen looks like afterwards, so the agent knows what happened.

**More than one agent?** Give each its own name, token and permissions: `ferry agent add` (see [docs/mcp.md](mcp.md)). Then `ferry agent require on` turns away agents without a token.

## Rules and approvals

For each kind of action you pick **Allow**, **Ask** or **Block**, in the Ferry phone app or in the Agents tab on the computer:

- **Read the screen**, **tap and type**, **open apps**, **read texts and call history**, **send messages and place calls**, and more.
- **Ask** shows an approval with the full details (the whole text message, the number) on the phone and the computer. Nothing happens until you answer.
- **Pause all agents** stops every agent at once. **Read-only** lets them look but not touch. A **pause before each tap** (0.7 s, on by default) gives you time to see it coming and stop it.
- **Take over:** one click hands the phone back to you, and the agent waits.
- **Kill switch:** a file named `STOP` in the Ferry folder stops all agent actions.

These rules are enforced on the phone, so they hold even if something on the computer misbehaves.

## Agents using your computer

Off by default, on Linux and Windows (new on Windows; on Windows it uses the main screen). With *Let agents use this computer* on (Agents tab), agents can take screenshots of your computer and click, scroll, type and press keys on it. That's handy for jobs that move between phone and laptop.

- You get a notice when an agent first acts on your computer.
- *Pause all agents* stops it, and every action shows in Activity.
- For two seconds after an agent acts, Ferry ignores clicks on its own approve, rules and resume buttons, so an agent can't click "Allow" for itself.

## Lessons

Show an agent how to do something instead of explaining it. With the phone on the USB cable, click **Record a lesson**, do the task on the phone, stop, and give it a name. Agents find it with `phone_lessons` and can watch the video. Protected apps are never recorded.

## Activity and logs

- **Activity tab:** what happened, live. Connections, files, and every agent step, with an outline round what the agent is about to touch.
- **`actions.log`:** every agent action, plus what you approved or denied.
- **`activity.log`:** connections and everyday events.

Both are in `~/.config/ferry` (Linux) or `%APPDATA%\ferry` (Windows).
