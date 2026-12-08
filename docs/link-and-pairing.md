# Link and pairing

The encrypted link joins the phone app and the desktop over TCP. The same format is implemented twice: [`engine/src/link.rs`](../engine/src/link.rs) and `Link.kt`. Change both together.

## Handshake

```
dialer   → "FRY1" | key id (8 bytes) | nonce_d (16 bytes)
listener → nonce_l (16 bytes)
```

The listener looks up the secret by key id and hangs up if it does not know it. Each side derives one key per direction:

```
key = HMAC-SHA256(secret, label | nonce_d | nonce_l)
label = "ferry phone>computer"  or  "ferry computer>phone"
```

Either side can dial. The labels follow the role (phone or computer), not who dialled.

## Frames

```
u32 length (big endian) | ChaCha20-Poly1305( type byte | payload )
```

The nonce is a counter per direction. A replayed, reordered, dropped or altered frame fails to decrypt and the link closes. A wrong secret is detected the same way, at the first frame. Maximum frame size is 8 MiB.

**What this does not give you:** there is no key exchange, so no forward secrecy. Someone who records the traffic and later obtains a pairing secret can decrypt it.

## Frame types

| # | Name | Direction | Payload |
|---|---|---|---|
| 1 | HELLO | phone → computer | `{name, model}` |
| 2 | WELCOME | computer → phone | `{name, trusted}` |
| 3 | ALLOW | phone → computer | You tapped Allow |
| 4 | DENY | phone → computer | You tapped Don't allow |
| 5 | PAIRED | computer → phone | `{id, secret}`, long-term |
| 6 | VIDEO_INFO | phone → computer | `{vw, vh, sw, sh}` |
| 7 | VIDEO | phone → computer | Raw H.264 |
| 8 | CMD | computer → phone | `{id, op, …}` |
| 9 | REPLY | phone → computer | `{id, ok, result or error}` |
| 10, 11 | PING, PONG | either | Echoed payload |
| 12 | BYE | either | |
| 13 | AUDIO | phone → computer | 48 kHz stereo 16-bit PCM |
| 14 | EVENT | phone → computer | `ask`, `ask_done`, `rules` |
| 15 | ANSWER | computer → phone | `{id, allow}` |
| 16 | FILE | either | Transfer control, JSON |
| 17 | FILE_DATA | either | 4-byte transfer id, then bytes |
| 18 | CLIP | either | `{text, paste}` or `{get: true}` |

## Secrets

| Secret | Made by | Lifetime |
|---|---|---|
| QR invite (8-byte id, 32-byte secret) | Computer | 5 minutes, one successful pairing; a new QR cancels the old |
| Typed code (16 characters, 80 random bits) | Phone | 5 minutes |
| Long-term (8-byte id, 32-byte secret) | Computer, after Allow | Until forgotten |

The QR content is:

```
ferry://pair?v=1&n=<computer name>&a=<ip:port,…>&i=<key id hex>&k=<secret base64url>
```

Opening such a link on the phone pairs the same way as scanning it. For the typed code, key id and secret are derived with HMAC from the code itself; the code is random, not chosen by a person, and avoids look-alike characters.

Long-term secrets are stored in `paired.json` on the computer (mode 0600 on Unix) and in the app's private preferences on the phone.

## Pairing

After the handshake, every path runs the same conversation:

```
phone    → HELLO
computer → WELCOME {trusted}
if not trusted:
  phone asks you → ALLOW or DENY   (up to 120 s)
  computer → PAIRED {id, secret}
```

### How the connection gets made

1. **QR, phone dials.** The phone tries every address in the invite at once.
2. **QR, computer dials.** A firewall on the computer often blocks incoming connections. While the QR is shown, the computer looks for the phone among its network neighbours, then sweeps its own subnets, and dials port 8768 with the invite secret. The neighbour list comes from `/proc/net/arp`, so that first step is Linux only.
3. **Typed code.** The phone shows its address and code; you enter both and the computer dials.
4. **Reconnect.** Both sides try: the phone dials saved computers every 3 s, and the computer dials the last known address of paired phones on port 8768.

While a new pairing is in progress, known peers are made to wait so two connections do not race. The phone serves one computer at a time.

## Files

```
sender   FILE {"t":"offer","id","name","size"}
receiver FILE {"t":"accept","id"}  or  {"t":"reject","id","why"}
sender   FILE_DATA: id + up to 48 KB, repeated
sender   FILE {"t":"end","id","sha256"}
receiver FILE {"t":"done","id","ok"}
```

The computer saves to `Downloads/Ferry` and never overwrites (`name (1).ext`). Ids are even when the computer starts a transfer and odd when the phone does. Agents have no way to send these frames through MCP.

## Network advice

Use the same Wi-Fi or a private network such as Tailscale. Both listening ports accept connections from the local network and reject peers without a known key id. Do not expose them, or an adb port, to the public internet.

## Debugging

| Variable (desktop) | Effect |
|---|---|
| `FERRY_DEBUG=1` | Print pairing steps |
| `FERRY_STATS=1` | Print frame rate and decode time |
| `FERRY_NO_USB=1` | Force the Wi-Fi path with the cable plugged in |
| `FERRY_NAME` | Override the computer name |

`cargo run --example dial_phone` (in `engine/`, with `FERRY_PHONE_ADDR` and `FERRY_PHONE_CODE`) acts as the computer without the window.
