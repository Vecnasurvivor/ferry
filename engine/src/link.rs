//! The encrypted link between a phone and a computer. Same wire format on both sides (see `Link.kt` on the phone).
//!
//! Setup: whoever dials sends `FRY1`, an 8-byte key id and a random 16-byte nonce. The listener looks the secret up by
//! key id and answers with its own nonce. Both sides then derive one key per direction from the 32-byte secret
//! (HMAC-SHA256 over a label and both nonces). The secret comes from the QR code, or later from the long-term
//! secret the computer hands out when the phone says Allow. Nothing is ever derived from something a person typed
//! except the 16-character fallback code, which is itself 80 random bits (not a password someone chose).
//!
//! Frames: u32 length, then ChaCha20-Poly1305 of [type byte, payload]. The nonce is a per-direction counter, so a
//! replayed, reordered or altered frame fails to decrypt and the link closes.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use chacha20poly1305::{aead::Aead, ChaCha20Poly1305, KeyInit};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream},
    sync::Mutex,
    time::Duration,
};

pub type Secret = [u8; 32];
pub type KeyId = [u8; 8];

/// Frame types.
pub mod ty {
    pub const HELLO: u8 = 1; // phone -> computer: {"name", "model"}
    pub const WELCOME: u8 = 2; // computer -> phone: {"name", "trusted"}
    pub const ALLOW: u8 = 3; // phone -> computer: the person tapped Allow
    pub const DENY: u8 = 4; // phone -> computer: the person tapped Don't allow
    pub const PAIRED: u8 = 5; // computer -> phone: {"id", "secret"} long-term, saved on both sides
    pub const VIDEO_INFO: u8 = 6; // phone -> computer: {"vw","vh","sw","sh"}, then VIDEO frames follow
    pub const VIDEO: u8 = 7; // phone -> computer: raw H.264
    pub const CMD: u8 = 8; // computer -> phone: {"id","op",...}
    pub const REPLY: u8 = 9; // phone -> computer: {"id","ok","result"|"error"}
    pub const PING: u8 = 10; // either way, echoed back as PONG with the same payload
    pub const PONG: u8 = 11;
    pub const BYE: u8 = 12;
    pub const AUDIO: u8 = 13; // phone -> computer: 48 kHz stereo 16-bit PCM
    pub const EVENT: u8 = 14; // phone -> computer: {"e":"ask"|"ask_done"|"rules", ...}
    pub const ANSWER: u8 = 15; // computer -> phone: {"id","allow"} you answered an approval on the computer
    pub const FILE: u8 = 16; // either way: file transfer control, JSON (see transfer.rs)
    pub const FILE_DATA: u8 = 17; // either way: 4-byte transfer id, then file bytes
    pub const CLIP: u8 = 18; // either way: {"text","paste"} set the clipboard, or {"get":true} asks for it
}

const MAGIC: &[u8; 4] = b"FRY1";
const MAX_FRAME: usize = 8 << 20;

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("hmac takes any key length");
    for p in parts {
        m.update(p);
    }
    m.finalize().into_bytes().into()
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the system has no random numbers");
    b
}

/// The 16-character fallback code (dashes and case do not matter) turned into a key id and a secret.
pub fn from_code(code: &str) -> (KeyId, Secret) {
    let clean: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
    let id = hmac(b"ferry code id", &[clean.as_bytes()]);
    (id[..8].try_into().unwrap(), hmac(b"ferry code secret", &[clean.as_bytes()]))
}

struct Half {
    cipher: ChaCha20Poly1305,
    counter: u64,
}

impl Half {
    fn new(key: [u8; 32]) -> Half {
        Half { cipher: ChaCha20Poly1305::new_from_slice(&key).unwrap(), counter: 0 }
    }

    fn nonce(&mut self) -> [u8; 12] {
        let mut n = [0u8; 12];
        n[4..].copy_from_slice(&self.counter.to_be_bytes());
        self.counter += 1;
        n
    }
}

pub struct Link {
    /// Kept to be able to close the connection from any thread.
    socket: TcpStream,
    tx: Mutex<(TcpStream, Half)>,
    rx: Mutex<(TcpStream, Half)>,
    pub key_id: KeyId,
    pub peer: SocketAddr,
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

impl Link {
    fn finish(stream: TcpStream, secret: &Secret, key_id: KeyId, nd: &[u8; 16], nl: &[u8; 16], as_phone: bool) -> io::Result<Link> {
        let key = |label: &str| hmac(secret, &[label.as_bytes(), nd, nl]);
        let (send, recv) = if as_phone { (key("ferry phone>computer"), key("ferry computer>phone")) } else { (key("ferry computer>phone"), key("ferry phone>computer")) };
        stream.set_nodelay(true)?;
        stream.set_read_timeout(None)?;
        Ok(Link {
            peer: stream.peer_addr()?,
            tx: Mutex::new((stream.try_clone()?, Half::new(send))),
            rx: Mutex::new((stream.try_clone()?, Half::new(recv))),
            socket: stream,
            key_id,
        })
    }

    /// We open the connection (the phone does this after scanning a QR code).
    pub fn dial(addr: SocketAddr, id: KeyId, secret: &Secret, as_phone: bool, timeout: Duration) -> io::Result<Link> {
        let mut s = TcpStream::connect_timeout(&addr, timeout)?;
        s.set_read_timeout(Some(timeout))?;
        let nd = random::<16>();
        let mut hello = MAGIC.to_vec();
        hello.extend(id);
        hello.extend(nd);
        s.write_all(&hello)?;
        let mut nl = [0u8; 16];
        s.read_exact(&mut nl)?;
        Self::finish(s, secret, id, &nd, &nl, as_phone)
    }

    /// Someone connected to us. `lookup` finds the secret for a key id (None: not a known pairing, hang up).
    pub fn accept(mut s: TcpStream, lookup: &dyn Fn(&KeyId) -> Option<Secret>, as_phone: bool) -> io::Result<Link> {
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut head = [0u8; 28];
        s.read_exact(&mut head)?;
        if &head[..4] != MAGIC {
            return Err(bad("not a Ferry connection"));
        }
        let id: KeyId = head[4..12].try_into().unwrap();
        let nd: [u8; 16] = head[12..].try_into().unwrap();
        let secret = lookup(&id).ok_or_else(|| bad("unknown pairing"))?;
        let nl = random::<16>();
        s.write_all(&nl)?;
        Self::finish(s, &secret, id, &nd, &nl, as_phone)
    }

    pub fn send(&self, kind: u8, payload: &[u8]) -> io::Result<()> {
        let mut plain = Vec::with_capacity(payload.len() + 1);
        plain.push(kind);
        plain.extend(payload);
        let mut g = self.tx.lock().unwrap();
        let nonce = g.1.nonce();
        let ct = g.1.cipher.encrypt(&nonce.into(), plain.as_slice()).map_err(|_| bad("encrypt failed"))?;
        let mut out = (ct.len() as u32).to_be_bytes().to_vec();
        out.extend(ct);
        g.0.write_all(&out)
    }

    /// Waits for the next frame. Any error (also a frame that fails the check) means the link is over.
    pub fn recv(&self) -> io::Result<(u8, Vec<u8>)> {
        let mut g = self.rx.lock().unwrap();
        let mut len = [0u8; 4];
        g.0.read_exact(&mut len)?;
        let len = u32::from_be_bytes(len) as usize;
        if !(17..=MAX_FRAME).contains(&len) {
            return Err(bad("bad frame size"));
        }
        let mut ct = vec![0u8; len];
        g.0.read_exact(&mut ct)?;
        let counter = g.1.counter;
        let nonce = g.1.nonce();
        let mut plain = g.1.cipher.decrypt(&nonce.into(), ct.as_slice()).map_err(|_| bad(&format!("frame #{counter} ({len} bytes) failed the check")))?;
        let kind = plain.remove(0);
        Ok((kind, plain))
    }

    pub fn set_recv_timeout(&self, t: Option<Duration>) {
        let _ = self.rx.lock().unwrap().0.set_read_timeout(t);
    }

    pub fn close(&self) {
        let _ = self.socket.shutdown(std::net::Shutdown::Both);
    }
}

/// What the QR code carries: where the computer can be reached, the one-time secret and the computer's name.
#[derive(Debug, PartialEq)]
pub struct Invite {
    pub name: String,
    pub addrs: Vec<String>,
    pub id: KeyId,
    pub secret: Secret,
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Undoes `%XX` escapes (as in a URL).
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        match (b[i], b.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Invite {
    pub fn to_url(&self) -> String {
        format!("ferry://pair?v=1&n={}&a={}&i={}&k={}", encode(&self.name), self.addrs.join(","), crate::hex(&self.id), B64.encode(self.secret))
    }

    pub fn from_url(url: &str) -> Option<Invite> {
        let query = url.strip_prefix("ferry://pair?")?;
        let get = |key: &str| query.split('&').find_map(|p| p.strip_prefix(key)?.strip_prefix('=').map(percent_decode));
        if get("v")? != "1" {
            return None;
        }
        Some(Invite {
            name: get("n")?,
            addrs: get("a")?.split(',').map(String::from).collect(),
            id: crate::unhex(&get("i")?)?,
            secret: B64.decode(get("k")?).ok()?.try_into().ok()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};

    /// A phone dials a computer on this machine. Returns both ends.
    fn pair(phone_secret: Secret, computer_secret: Secret) -> (io::Result<Link>, io::Result<Link>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let id = [7u8; 8];
        let computer = thread::spawn(move || Link::accept(l.accept().unwrap().0, &move |k| (k == &id).then_some(computer_secret), false));
        let phone = Link::dial(addr, id, &phone_secret, true, Duration::from_secs(2));
        (phone, computer.join().unwrap())
    }

    #[test]
    fn frames_go_both_ways() {
        let (phone, computer) = pair([1; 32], [1; 32]);
        let (phone, computer) = (phone.unwrap(), computer.unwrap());
        phone.send(ty::HELLO, b"my phone").unwrap();
        assert_eq!(computer.recv().unwrap(), (ty::HELLO, b"my phone".to_vec()));
        for i in 0..5u8 {
            computer.send(ty::CMD, &[i; 3]).unwrap();
            assert_eq!(phone.recv().unwrap(), (ty::CMD, vec![i; 3]));
        }
        let big = vec![9u8; 300_000];
        let sender = thread::spawn(move || phone.send(ty::VIDEO, &big).unwrap());
        assert_eq!(computer.recv().unwrap().1.len(), 300_000);
        sender.join().unwrap();
    }

    #[test]
    fn wrong_secret_cannot_talk() {
        let (phone, computer) = pair([1; 32], [2; 32]);
        let (phone, computer) = (phone.unwrap(), computer.unwrap());
        phone.send(ty::HELLO, b"hi").unwrap();
        assert!(computer.recv().is_err(), "a frame made with another secret must not pass");
    }

    #[test]
    fn unknown_pairing_is_refused() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = thread::spawn(move || Link::accept(l.accept().unwrap().0, &|_| None, false).is_err());
        let _ = Link::dial(addr, [1; 8], &[1; 32], true, Duration::from_secs(2));
        assert!(h.join().unwrap());
    }

    #[test]
    fn a_missing_frame_ends_the_link() {
        let (phone, computer) = pair([5; 32], [5; 32]);
        let (phone, computer) = (phone.unwrap(), computer.unwrap());
        phone.send(ty::PING, b"x").unwrap();
        assert!(computer.recv().is_ok());
        phone.send(ty::PING, b"y").unwrap();
        // The receiver's counter is out of step, as after a dropped or replayed frame.
        computer.rx.lock().unwrap().1.counter += 1;
        assert!(computer.recv().is_err());
    }

    #[test]
    fn the_typed_code_is_forgiving_but_stable() {
        assert_eq!(from_code("kq7m-2xd9-wb4r-n6ht"), from_code("KQ7M2XD9WB4RN6HT"));
        assert_ne!(from_code("KQ7M2XD9WB4RN6HT").1, from_code("KQ7M2XD9WB4RN6HU").1);
    }

    #[test]
    fn the_qr_text_round_trips() {
        let inv = Invite { name: "Work laptop & co".into(), addrs: vec!["192.168.1.20:8767".into(), "10.0.0.5:8767".into()], id: random(), secret: random() };
        assert_eq!(Invite::from_url(&inv.to_url()), Some(inv));
        assert_eq!(Invite::from_url("https://example.com"), None);
        assert_eq!(Invite::from_url("ferry://pair?v=1&n=x&a=1.1.1.1:1&i=zz&k=AA"), None);
    }
}
