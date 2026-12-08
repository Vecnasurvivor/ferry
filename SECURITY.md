# Security

Ferry gives an AI agent the same view and touch access to your phone that you have. Treat it like handing someone your unlocked phone.

## What the guards do and do not do

- They block apps with banking, wallet, payment, crypto and password-manager style package names, offer a read-only mode and a kill switch, and log every action. Over the Ferry link the phone alone decides which apps are protected, from your choices there; the computer applies its own list only to ADB.
- They match on package names, so an app with an unusual name is not covered. They are a seatbelt, not a vault.
- Text on screen (a web page, a message) can contain instructions meant to trick an agent. Do not leave an agent unattended on a phone with private data.

## Smooth video without asking (off unless you allow it)

`adb shell appops set com.ferry.app PROJECT_MEDIA allow` lets Ferry record the screen and app sound without Android's question. The paired computer then gets smooth video when you open the screen there, with nothing tapped on the phone; the phone shows its sharing notification, and recording stops when you leave the view or the computer disconnects. Protected apps are still never sent. Undo with `appops set com.ferry.app PROJECT_MEDIA default`.

## Fast mode over Wi-Fi (off unless you turn it on)

It switches on Android's wireless debugging (`adb tcpip 5555`). Computers you approved for USB debugging can then control the phone over the network without Ferry: Ferry's protected apps, rules and Pause do not apply to anything using `adb` directly, including another program or agent on your computer. The picture Ferry shows still hides protected apps. It ends when the phone restarts, or with Settings → Turn off. Do not leave it on in a network you do not trust.

## What your paired computer can do

Once paired, and while Ferry is on under Accessibility, the person at the computer can, with nothing tapped on the phone: see the screen (about one picture a second), wake the phone, type on it including the lock screen and password fields (agents are refused password fields), read the battery level, read, reply to and dismiss notifications, and, after you allow photos once, browse and copy your pictures. With All files access (optional) they can also move a picture to the phone's trash. Whoever controls your unlocked computer account therefore controls your phone: lock your computer. The phone shows a notification while its screen is being viewed. Only the apps on your protected list are held back: they are never shown and their notifications are not forwarded. When a floating menu or bubble covers the screen, Ferry goes by the app it last saw underneath, so an app opened entirely beneath such a cover could be missed; notifications marked secret stay on the phone. Other notifications are forwarded as they are, including one-time codes that arrive by SMS, email or chat; they pop up on the computer and its notification history may keep them. Agents get none of this: waking, the screen view and photos are refused for them, and notifications are never passed to them or written to a log. "Pause all agents" and read-only mode do not limit you; to cut the computer off, disconnect in the Ferry app or turn Ferry off in Accessibility.

## Good habits

- Register each agent (`ferry agent add`, see docs/mcp.md), give it only what it needs, then `ferry agent require on`.

- Use a spare phone, or a work profile, when you can.
- Connect over a private network (same Wi-Fi or Tailscale). Never expose an adb port to the public internet.
- Turn Wireless debugging off when you are done.
- Use `FERRY_READONLY=1` until you trust your setup.

## Reporting a vulnerability

Please open a private security advisory on the GitHub repository (Security tab, "Report a vulnerability") instead of a public issue.
