# MCP server

`ferry` is a Model Context Protocol server written directly against JSON-RPC, without an SDK. It reads one JSON message per line on stdin and writes one per line on stdout. Code: [`engine/src/mcp.rs`](../engine/src/mcp.rs).

## Register it

```bash
claude mcp add ferry -- /path/to/engine/target/release/ferry
```

```bash
codex mcp add ferry -- /path/to/engine/target/release/ferry
```

Agents run the **release binary**. Rebuild it after any engine change, or they keep running the old code.

## Protocol

| Method | Behaviour |
|---|---|
| `initialize` | Echoes the client's `protocolVersion` (default `2025-03-26`), declares `tools`, remembers `clientInfo.name` as the agent's name |
| `ping` | Empty result |
| `tools/list` | The eleven tools |
| `tools/call` | Guard checks, then the tool |
| notifications | Ignored |
| anything else | Error `-32601` |

Unparseable input gets error `-32700`. A tool that fails or is refused returns a normal result with `isError: true` and the reason as text, so the agent can read it.

## Tools

| Tool | Arguments | Kind | Returns |
|---|---|---|---|
| `phone_devices` | none | Meta | Device or link description |
| `phone_connect` | `host` | Meta | Connection message |
| `phone_screenshot` | none | Read | JPEG image (PNG over adb) |
| `phone_wait` | `text?`, `timeout_ms?` | Read | Waits for the screen to settle or `text` to appear, then lists it. Each look is a full read on the phone: with the Ask rule it asks every time |
| `phone_ui` | none | Read | One line per element: `Wi-Fi [clickable] @ 262,1446` |
| `phone_tap` | `x`, `y` | Act | `ok` |
| `phone_swipe` | `x1`, `y1`, `x2`, `y2`, `ms` (optional, 300) | Act | `ok` |
| `phone_type` | `text` | Act | `ok` |
| `phone_key` | `key` | Act (HOME, BACK, APP_SWITCH: Exit) | `ok` |
| `phone_open_app` | `package` | Act | `ok` |
| `phone_long_press` | `x`, `y`, `ms` (400 to 5000) | Act | `ok` |
| `phone_drag` | `x1`, `y1`, `x2`, `y2`, `ms` | Act | `ok` |

Coordinates are real screen pixels. `phone_ui` is cheaper and more exact than a screenshot.

## Order of checks

For each call, `ferry`:

1. Appends the call and its arguments to `actions.log`.
2. Refuses if the `STOP` file exists.
3. Refuses an **Act** tool in read-only mode.
4. For **Read** and **Act**, finds the target app (the `package` argument for `phone_open_app`, the foreground app for everything else) and refuses if it looks sensitive.
5. Validates arguments. `key` may contain only `A-Z`, `0-9`, `_`; `package` only letters, digits, `_`, `.`. These end up in shell commands on the adb path.

**Meta** and **Exit** calls skip step 4.

## Backends

`backend()` in [`lib.rs`](../engine/src/lib.rs):

- `FERRY_BACKEND=adb`: adb only. You opt in; the phone's own rules do not apply.
- Otherwise: `Remote`, which talks to the desktop app. With no encrypted link every call is refused.

### Through the desktop app

`Remote` reads `agent.json` and connects to `127.0.0.1:<port>`:

```
client: {"t":"hello","token":"…","name":"claude-code"}
hub:    {"t":"ok"}
client: {"t":"call","id":1,"tool":"phone_tap","args":{"x":100,"y":200}}
hub:    {"t":"res","id":1,"ok":true,"text":"ok"}
```

The hub checks its own guards, shows an outline for 0.7 s before a tap or swipe (Pause, Stop and Take over cancel it), then sends the command to the phone without the `"who":"you"` mark. It waits up to 60 s for the answer, which leaves room for a 30 s approval.

The guard in step 4 needs the foreground app, so `Remote` also makes an internal `phone_foreground` call. It is not a tool agents can list or call.

### When there is no link

No desktop app, no encrypted link (for example USB only), or a link that drops while sending: the call is refused with "No phone is linked". Ferry does not switch to adb by itself (it did before 2026-11-29). Set `FERRY_BACKEND=adb` to choose adb.

## Differences between the two backends

| | Desktop link (phone app) | adb |
|---|---|---|
| Screenshot | Accessibility service, about one per second, protected screens refused | `screencap -p` |
| UI listing | Accessibility tree, password fields hidden | `uiautomator dump` |
| Typing | Any language; password fields refused | ASCII only |
| Keys | HOME, BACK, APP_SWITCH, NOTIFICATIONS, QUICK_SETTINGS, LOCK, POWER, ENTER, VOLUME_UP, VOLUME_DOWN | Any `KEYCODE_<name>` |
| Open app | Launch intent | `monkey` launcher intent |
| Per-action rules | Yes | No |

Typing is ASCII only on the adb path.

adb calls are killed after 30 seconds. With more than one device, set `PHONE_SERIAL`.

## Settings

| Variable | Effect |
|---|---|
| `FERRY_READONLY=1` | Agents may look, not touch |
| `FERRY_ALLOW=pkg1,pkg2` | ADB only: exempt apps from the sensitive-app block (also `allow.txt`). Over the link the phone decides |
| `FERRY_BACKEND=adb` | Skip the desktop app |
| `FERRY_HOME` | Folder for settings and logs |
| file `NO_TAP_WAIT` | Skip the 0.7 s wait before an agent's tap (Agent Access page) |
| file `AUTO_CLIP` | The desktop app sends what you copy to the phone (Clipboard page) |
| `PHONE_SERIAL` | Which adb device |

`FERRY_*` variables also accept the old `DROIDHAND_*` names.

## What agents cannot do

There is no tool for files or the clipboard. Those link frames are only sent by the window and the phone screens, and the hub accepts only the fixed tool list in `agents::plan`.

## Adding a tool

1. Add a method to `Phone` (`phone.rs`) and implement it in `adb.rs` and `Remote` (`agents.rs`).
2. In `mcp.rs`: add it to `tools()`, give it a `Kind` in `run_tool`, handle it.
3. In `agents.rs`: map it to a phone command in `plan`.
4. In `Session.runCommand` (Android): handle the `op`, and call `check(...)` in `FerryService`.
5. Update the fake phones in the tests and the tool count in `lists_the_tools_and_initializes`.

Choose the `Kind` carefully: it decides which guards run.

## Testing

```bash
cd engine && cargo test
```

The tests use fake phones and a real encrypted link on localhost, so no device is needed.

## Agent identities and permissions

By default any agent that reaches the desktop app has full access (subject to the phone's rules). Register an agent to give it its own identity and only what it needs:

```bash
engine/target/release/ferry agent add my-agent --scopes screen.capture,ui.inspect,ui.interact
engine/target/release/ferry agent list
engine/target/release/ferry agent remove my-agent
engine/target/release/ferry agent require on   # turn away unregistered agents
```

| Scope | Tools |
|---|---|
| `screen.capture` | `phone_screenshot` |
| `ui.inspect` | `phone_ui` |
| `ui.interact` | tap, swipe, long press, drag, type, key, open app |

`add` prints the token once. Put it in that agent's MCP server entry as `FERRY_AGENT_TOKEN`. For a LangGraph agent using `langchain-mcp-adapters` (not tested here):

```python
MultiServerMCPClient({"ferry": {
    "transport": "stdio",
    "command": "/path/to/engine/target/release/ferry",
    "env": {"FERRY_AGENT_TOKEN": os.environ["FERRY_AGENT_TOKEN"]},
}})
```

- Permissions are checked on every call, so removing an agent works at once. The phone's rules still apply on top.
- The phone and the logs show the registered name. An unregistered agent borrowing it is marked "(unregistered)".
- With a token set, or registration required, `FERRY_BACKEND=adb` is ignored.
- **Limit:** a program running as your user can read or edit the files in the Ferry folder, or use adb itself. This separates well-behaved agents; it does not stop a hostile one.

## Actions answer with the screen

`phone_tap`, `phone_swipe`, `phone_long_press`, `phone_drag`, `phone_type`, `phone_key` and `phone_open_app` answer with two parts: the action's result, then the screen once it settles (first line: `settled after N ms`). Pass `"read": false` to skip the second part. With the Ferry app, the phone waits by its own screen-change events (also for `phone_wait`); over adb, or with an older app, the computer reads the screen every 250 ms instead. If reading is not allowed, the action still succeeds and the second part says why.

## When the link drops

A call made while the phone is not linked waits up to 15 seconds for it to come back, and an agent started before the app waits up to 8 seconds for a restarting app. `activity.log` records `Ferry started`, `Phone link up` and `Phone link lost: <reason>`.

## Repeat tapping

`phone_repeat_tap {x, y, min_gap_ms, max_gap_ms, max_ms}` taps one point again and again, run by the phone itself: a random gap in the range (30 ms to 5 s) plus the tap itself (about 8 ms and Android's own overhead), for at most `max_ms` (100 ms to 10 min). It returns at once. `phone_repeat_stop {}` answers `stopped: <why>; <n> taps`; if the run already ended, it says why it did. One run at a time. Guards for tapping apply once, at the start; Send and Call buttons are refused. It stops on: Pause all or the pill's Stop, read-only, a protected app, another app in front, screen off or locked, link lost, the agent paused, stopped, taken over or gone, you using the phone from the computer, or a touch that cancels a tap (a finger between two taps may be missed).

