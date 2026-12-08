# Architecture

## Processes

```
 AI agent (Claude Code, Codex)
        │ MCP: JSON-RPC over stdin/stdout
        ▼
 ferry  (engine, one per agent session) ─ only FERRY_BACKEND=adb ┐
        │ line JSON on 127.0.0.1, token from agent.json          │
        ▼                                                        │
 ferry-desktop  (AgentHub + pairing Hub + window)                │
        │                    │                                   │
        │ encrypted link     │ USB: scrcpy server via adb        │
        │ (TCP, Wi-Fi)       │ (your picture and input only)     │
        ▼                    ▼                                   ▼
 Android phone:  Ferry app                    scrcpy server / adb shell
                 (Accessibility + MediaProjection)
```

The desktop app is the hub. It holds the one encrypted link to the phone, and every agent goes through it. The `ferry` MCP process never opens a link of its own.

## Engine modules

| File | Responsibility |
|---|---|
| `main.rs` | The MCP read, handle, write loop |
| `mcp.rs` | JSON-RPC, tool definitions, computer-side guards, action log |
| `phone.rs` | The `Phone` trait every backend implements |
| `registry.rs` | Registered agents: tokens (hashed) and their permissions |
| `adb.rs` | `Phone` through the `adb` command |
| `agents.rs` | `AgentHub` (in the desktop) and `Remote` (in `ferry`) |
| `guard.rs` | Sensitive-app list, settings files, home folder |
| `link.rs` | Encrypted framing and the QR invite |
| `pairing.rs` | Computer side of pairing and reconnecting |
| `transfer.rs` | Files and clipboard, for you only |
| `lib.rs` | `backend()`: picks adb or the desktop hub |

## Desktop modules

| File | Responsibility |
|---|---|
| `main.rs` | Window, pages, connection loop, mouse and keyboard |
| `stream.rs` | USB and Direct video, input, sound |
| `pair.rs` | Pairing screen (QR and code) |
| `agent_ui.rs` | Agent tab: agents, steps, outline, approvals |
| `files_ui.rs` | Files and clipboard page; `chooser.py` opens the file dialog |
| `theme.rs`, `icons.rs` | Look |

## Choosing the picture

`keep_connected` in `desktop/src/main.rs` loops:

1. If `adb devices` shows a ready phone, use **USB**. While USB runs, `keep_agent_link` still tries to hold an encrypted Wi-Fi link to the phone app, so that agents meet the phone's rules.
2. Otherwise, if the pairing hub has a phone ready, use **Direct**.
3. Otherwise, quietly dial the phones already paired, then retry.

## Ports

| Port | Who listens | For |
|---|---|---|
| 8767 (up to 8786 if taken) | Desktop, all interfaces | Phones connecting in |
| 8768 | Phone | Computers connecting in |
| 27183 | `adb forward` on localhost | scrcpy server (USB) |
| random | Desktop, `127.0.0.1` only | Local MCP clients |

## State on the computer

Everything is in the Ferry home folder: `$FERRY_HOME`, else `ferry` under `%APPDATA%`, `$XDG_CONFIG_HOME` or `~/.config`.

| File | Content |
|---|---|
| `paired.json` | Paired phones and their long-term secrets (mode 0600 on Unix) |
| `agent.json` | Local hub port and token (mode 0600 on Unix), rewritten at each desktop start |
| `actions.log` | Every MCP tool call with its arguments, including typed text |
| `activity.log` | Desktop events such as connections and screenshots |
| `clipboard.json` | Clipboard history |
| `STOP` | Kill switch, if present |
| `READONLY` | Read-only mode, if present |
| `allow.txt` | Apps exempt from the sensitive-app block |

On the phone: settings and paired computers are in the app's `SharedPreferences`, agent activity in `filesDir/activity.log`.

## Where the guards sit

An agent action passes up to three layers.

| Guard | `ferry` (`mcp::check`) | Desktop (`AgentHub::call`) | Phone (`FerryService.check`) |
|---|---|---|---|
| Kill switch | `STOP` file | `STOP` file | "Pause all agents" switch |
| Read-only | `FERRY_READONLY` or `READONLY` | `READONLY` file | Read-only switch |
| Sensitive apps | Yes | No | Yes (own allow list) |
| Per-agent pause, stop | No | Yes | No |
| Take over | No | Yes | No |
| Per-action Allow, Ask, Block | No | No | Yes |

With `FERRY_BACKEND=adb`, **only the first column applies**.

Things that differ between layers:

- `ferry` reads `FERRY_READONLY`, `READONLY` and the allow list **once, at startup**. The hub and the phone read their switches on every call. `STOP` is checked every time everywhere. So switching read-only on in the app does not reach an already running `ferry` that is using the adb fallback.
- The desktop and the phone keep **separate allow lists**. To let an agent use a sensitive app over the link, add it in both places.
- HOME, BACK and APP_SWITCH count as "leaving" and pass read-only in `ferry` and on the phone. The hub, when the `READONLY` file exists, refuses them too.

## Trust boundaries

- **The paired computer is trusted.** The phone treats a command marked `"who":"you"` as yours and skips the agent guards. The hub never adds that mark to agent calls, but any program holding a pairing secret could.
- **The guards constrain agents that use the MCP tools.** An agent that also has a shell on the same computer, under your user, could run `adb` directly or read files in the Ferry folder.
- **Name matching is approximate.** A sensitive app with an unusual package name is not caught. If the foreground app cannot be determined, the sensitive-app check lets the call through.
- **Screen content is untrusted.** Text on the phone may try to instruct an agent.
