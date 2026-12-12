//! The computer's side of pairing. Listens for phones, hands out the QR invite, asks the phone to Allow,
//! remembers paired phones (home folder, `paired.json`) and hands a ready link to the desktop app.
//!
//! The steps, the same for a QR scan (phone dials us) and for the typed code (we dial the phone):
//!   phone: HELLO {name}  ->  computer: WELCOME {name, trusted}
//!   if not trusted yet: the phone asks its owner, then sends ALLOW or DENY.
//!   on ALLOW the computer sends PAIRED {id, secret}: a new long-term secret both sides save,
//!   so the next time the phone reconnects by itself, without a QR code.

use crate::link::{from_code, random, ty, Invite, KeyId, Link, Secret};
use crate::{hex, unhex};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use serde_json::{json, Value};
use std::{
    fs,
    net::{SocketAddr, TcpListener, ToSocketAddrs},
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

pub const PORT: u16 = 8767;
/// The phone listens here while it shows its pairing code.
pub const PHONE_PORT: u16 = 8768;
const INVITE_LIFETIME: Duration = Duration::from_secs(5 * 60);

/// This computer's id for Ferry anywhere, once `start_anywhere` has read its key.
static MY_ANYWHERE_ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// When dialling a phone through Ferry anywhere last failed: wait 30 s before the next try (the public relays are shared).
static ANYWHERE_FAILED: Mutex<Option<Instant>> = Mutex::new(None);
/// Counts finished handshakes, so a dial can tell whether the phone took it.
static WELCOMED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Waiting,
    /// A phone connected and its owner is deciding.
    Asking(String),
    Denied(String),
    Failed(String),
    Connected(String),
}

/// A phone that is allowed in and ready to be used.
pub struct Ready {
    pub link: Arc<Link>,
    pub phone: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Paired {
    pub id: KeyId,
    pub secret: Secret,
    pub name: String,
    /// The phone's last known address (just the IP), so the computer can dial it by itself next time.
    pub addr: String,
    /// The phone's key for Ferry anywhere (64 hex characters, learned over the trusted link), or empty.
    pub iroh: String,
}

struct State {
    invite: Option<(KeyId, Secret, Instant)>,
    paired: Vec<Paired>,
    status: Status,
    ready: Option<Ready>,
}

#[derive(Clone)]
pub struct Hub {
    state: Arc<Mutex<State>>,
    file: PathBuf,
    pub name: String,
    pub port: u16,
    /// True while a background attempt to reach known phones is running.
    trying: Arc<std::sync::atomic::AtomicBool>,
    /// True while a search for a phone that scanned our QR code is running.
    searching: Arc<std::sync::atomic::AtomicBool>,
    /// When the pairing screen was last drawn: while it is open, pairing comes first and known phones are left alone.
    pairing_seen: Arc<Mutex<Option<Instant>>>,
}

/// FERRY_DEBUG=1 prints what the pairing steps are doing to stderr.
fn debug(msg: &str) {
    if crate::guard::env_var("FERRY_DEBUG").is_some() {
        eprintln!("[ferry pairing] {msg}");
    }
}

fn load(file: &PathBuf) -> Vec<Paired> {
    let v: Value = fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| {
                    Some(Paired { id: unhex(p["id"].as_str()?)?, secret: B64.decode(p["secret"].as_str()?).ok()?.try_into().ok()?, name: p["name"].as_str()?.to_string(), addr: p["addr"].as_str().unwrap_or("").to_string(), iroh: p["iroh"].as_str().unwrap_or("").to_string() })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn save(file: &PathBuf, paired: &[Paired]) {
    let list: Vec<Value> = paired.iter().map(|p| json!({"id": hex(&p.id), "secret": B64.encode(p.secret), "name": p.name, "addr": p.addr, "iroh": p.iroh})).collect();
    let _ = fs::write(file, Value::Array(list).to_string());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(file, fs::Permissions::from_mode(0o600)); // it holds secrets
    }
}

/// Every IPv4 address of this computer except loopback and link-local ones.
pub fn addresses() -> Vec<String> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter(|i| !["docker", "br-", "veth", "virbr", "tailscale"].iter().any(|p| i.name.starts_with(p))) // not reachable from a phone; they only make the QR code denser
        .filter_map(|i| match i.ip() {
            std::net::IpAddr::V4(ip) if !ip.is_link_local() => Some(ip.to_string()),
            _ => None,
        })
        .collect()
}

/// Other devices on this network that this computer has talked to recently (from the system's neighbour table).
fn arp_neighbours() -> Vec<String> {
    fs::read_to_string("/proc/net/arp")
        .unwrap_or_default()
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.len() >= 4 && f[2] != "0x0" && f[3] != "00:00:00:00:00:00").then(|| f[0].to_string())
        })
        .collect()
}

pub fn computer_name() -> String {
    if let Some(n) = crate::guard::env_var("FERRY_NAME") {
        return n; // lets a second copy for testing have its own name
    }
    std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).or_else(|| std::env::var("COMPUTERNAME").ok()).unwrap_or_else(|| "This computer".into())
}

impl Hub {
    /// Starts listening for phones. `home` is where `paired.json` lives.
    pub fn start(home: PathBuf, name: String) -> std::io::Result<Hub> {
        let (listener, port) = (PORT..PORT + 20)
            .find_map(|p| TcpListener::bind(("0.0.0.0", p)).ok().map(|l| (l, p)))
            .ok_or_else(|| std::io::Error::other("no free port to listen on"))?;
        let file = home.join("paired.json");
        let hub = Hub { state: Arc::new(Mutex::new(State { invite: None, paired: load(&file), status: Status::Waiting, ready: None })), file, name, port, trying: Arc::new(std::sync::atomic::AtomicBool::new(false)), searching: Arc::new(std::sync::atomic::AtomicBool::new(false)), pairing_seen: Arc::new(Mutex::new(None)) };
        let h = hub.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let h = h.clone();
                thread::spawn(move || {
                    let st = h.state.clone();
                    let lookup = move |id: &KeyId| st.lock().unwrap().secret_for(id);
                    let from = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
                    match Link::accept(stream, &lookup, false) {
                        Ok(link) => h.negotiate(link, false),
                        Err(e) => debug(&format!("{from}: handshake failed: {e}")),
                    }
                });
            }
        });
        Ok(hub)
    }

    /// Ferry anywhere: starts this computer's iroh endpoint in the background, with a key kept in `iroh.key` beside
    /// paired.json, so paired phones can be reached over any network. `FERRY_NO_ANYWHERE=1` turns it off.
    pub fn start_anywhere(&self) {
        if std::env::var_os("FERRY_NO_ANYWHERE").is_some() {
            return;
        }
        let key_file = self.file.with_file_name("iroh.key");
        let key = fs::read_to_string(&key_file).ok().and_then(|t| unhex::<32>(t.trim())).unwrap_or_else(|| {
            let k = ferry_tunnel::new_secret();
            let _ = fs::write(&key_file, hex(&k));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&key_file, fs::Permissions::from_mode(0o600));
            }
            k
        });
        let _ = MY_ANYWHERE_ID.set(ferry_tunnel::id_of(key)); // known at once, so the very next phone gets it in WELCOME
        thread::spawn(move || {
            match ferry_tunnel::start(key) {
                Ok(_) => debug("anywhere: ready"),
                Err(e) => debug(&format!("anywhere could not start: {e}")),
            }
        });
    }

    /// "direct" or "relay" while the phone is connected from anywhere, None on the local network.
    pub fn anywhere_path(&self) -> Option<&'static str> {
        let s = self.state.lock().unwrap();
        let ready = s.ready.as_ref()?;
        if !ready.link.peer.ip().is_loopback() {
            return None;
        }
        let iroh = s.paired.iter().find(|p| p.id == ready.link.key_id)?.iroh.clone();
        ferry_tunnel::get()?.path(&iroh)
    }

    /// A fresh QR invite. The older one stops working at once.
    pub fn new_invite(&self) -> Invite {
        let (id, secret) = (random::<8>(), random::<32>());
        let mut state = self.state.lock().unwrap();
        state.invite = Some((id, secret, Instant::now() + INVITE_LIFETIME));
        if !matches!(state.status, Status::Asking(_)) {
            state.status = Status::Waiting; // a new invite starts a new pairing, whatever happened before
        }
        drop(state);
        Invite { name: self.name.clone(), addrs: addresses().into_iter().take(3).map(|a| format!("{a}:{}", self.port)).collect(), id, secret } // few addresses = a small, easy QR code
    }

    pub fn status(&self) -> Status {
        self.state.lock().unwrap().status.clone()
    }

    pub fn set_status(&self, s: Status) {
        self.state.lock().unwrap().status = s;
    }

    pub fn take_ready(&self) -> Option<Ready> {
        self.state.lock().unwrap().ready.take()
    }

    /// What to tell an agent when no phone is linked: the one real thing that is missing.
    pub fn link_hint(&self) -> String {
        let names: Vec<String> = self.paired().into_iter().map(|p| format!("\"{}\"", p.name)).collect();
        if names.is_empty() {
            "No phone has been paired with this computer yet. One time only: the person opens the Ferry desktop app and scans its code with Ferry on the phone.".into()
        } else {
            format!("Cannot reach the paired phone {}. Either Ferry is not open on the phone, or the phone and this computer are not on the same Wi-Fi: ask the person to open Ferry on the phone.", names.join(" or "))
        }
    }

    pub fn paired(&self) -> Vec<Paired> {
        self.state.lock().unwrap().paired.clone()
    }

    pub fn forget(&self, id: KeyId) {
        let mut s = self.state.lock().unwrap();
        s.paired.retain(|p| p.id != id);
        save(&self.file, &s.paired);
    }

    /// Dials a phone we already know. The phone listens on its own port while it is paired, and a firewall on this
    /// computer only blocks connections coming in, not ones going out, so this works where the phone dialling us does not.
    pub fn connect_known(&self, id: KeyId, manual: bool) {
        let Some(p) = self.state.lock().unwrap().paired.iter().find(|p| p.id == id).cloned() else { return };
        let hub = self.clone();
        thread::spawn(move || {
            if let Err(why) = hub.dial_known(&p) {
                debug(&format!("could not reach {}: {why}", p.name));
                if manual {
                    hub.set_status(Status::Failed(format!("Could not reach {}. Is Ferry open on the phone, on this Wi-Fi?", p.name)));
                }
            }
        });
    }

    /// The pairing screen calls this every time it is drawn.
    pub fn pairing_screen_open(&self) {
        *self.pairing_seen.lock().unwrap() = Some(Instant::now());
    }

    /// Quietly tries every known phone once. Call it now and then while no phone is connected.
    pub fn try_known(&self) {
        if self.pairing_seen.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_secs(3)) {
            return; // someone is pairing a new phone right now: do not race it with a reconnect
        }
        if self.trying.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let hub = self.clone();
        thread::spawn(move || {
            for p in hub.paired() {
                if hub.dial_known(&p).is_ok() {
                    break;
                }
            }
            hub.trying.store(false, std::sync::atomic::Ordering::Relaxed);
        });
    }

    /// After someone scans our QR code, the phone tries to reach us, and a firewall on this computer may drop that. Connections
    /// this computer makes itself are allowed, so look for the phone on the local network and dial it with the QR code's secret.
    /// The phone listens for that while it waits (see `Session.connect` in the Android app). `sweep` also tries every address in
    /// our own subnets, not only the neighbours this computer has already seen.
    pub fn find_scanning_phone(&self, sweep: bool) {
        use std::sync::atomic::Ordering::Relaxed;
        let Some((id, secret)) = self.state.lock().unwrap().invite.filter(|(_, _, until)| Instant::now() < *until).map(|(id, secret, _)| (id, secret)) else { return };
        if self.searching.swap(true, Relaxed) {
            return;
        }
        let hub = self.clone();
        thread::spawn(move || {
            let mut candidates = arp_neighbours();
            if sweep {
                for own in addresses().into_iter().filter(|a| !a.starts_with("172.17.") && !a.starts_with("172.18.")) { // not Docker's virtual networks
                    if let Some((net, me)) = own.rsplit_once('.') {
                        candidates.extend((1..255).map(|n| format!("{net}.{n}")).filter(|ip| ip.rsplit('.').next() != Some(me)));
                    }
                }
            }
            candidates.sort();
            candidates.dedup();
            debug(&format!("looking for the phone among {} addresses", candidates.len()));
            let found = Arc::new(std::sync::atomic::AtomicBool::new(false));
            for chunk in candidates.chunks(48) {
                let handles: Vec<_> = chunk
                    .iter()
                    .map(|ip| {
                        let (hub, found, ip) = (hub.clone(), found.clone(), ip.clone());
                        thread::spawn(move || {
                            let Ok(addr) = format!("{ip}:{PHONE_PORT}").parse::<SocketAddr>() else { return };
                            if found.load(Relaxed) {
                                return;
                            }
                            if let Ok(link) = Link::dial(addr, id, &secret, false, Duration::from_millis(600)) {
                                if !found.swap(true, Relaxed) {
                                    debug(&format!("found the phone at {ip}"));
                                    hub.negotiate(link, true);
                                }
                            }
                        })
                    })
                    .collect();
                for h in handles {
                    let _ = h.join();
                }
                if found.load(Relaxed) {
                    break;
                }
            }
            hub.searching.store(false, Relaxed);
        });
    }

    /// The local network first; if the phone is not there, Ferry anywhere (when both sides have it).
    fn dial_known(&self, p: &Paired) -> std::io::Result<()> {
        let lan = format!("{}:{PHONE_PORT}", p.addr).parse::<SocketAddr>().map_err(|_| std::io::Error::other("no address known yet"));
        let mut via_anywhere = false;
        let link = match lan.and_then(|addr| Link::dial(addr, p.id, &p.secret, false, Duration::from_millis(1200))) {
            Ok(link) => link,
            Err(e) => {
                let Some(t) = ferry_tunnel::get().filter(|_| !p.iroh.is_empty()) else { return Err(e) };
                if ANYWHERE_FAILED.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
                    return Err(e);
                }
                let tried = t.dial(&p.iroh, Duration::from_secs(15)).and_then(|addr| Link::dial(addr, p.id, &p.secret, false, Duration::from_secs(8)));
                match tried {
                    Ok(link) => {
                        debug(&format!("{}: reached from anywhere", p.name));
                        via_anywhere = true;
                        link
                    }
                    Err(e) => {
                        debug(&format!("{}: not reachable from anywhere either: {e}", p.name));
                        *ANYWHERE_FAILED.lock().unwrap() = Some(Instant::now());
                        return Err(e);
                    }
                }
            }
        };
        let before = WELCOMED.load(std::sync::atomic::Ordering::Relaxed);
        self.negotiate(link, true);
        if via_anywhere && WELCOMED.load(std::sync::atomic::Ordering::Relaxed) == before {
            // The phone answered but did not take us (it still holds an older link): wait before using the relay again.
            *ANYWHERE_FAILED.lock().unwrap() = Some(Instant::now());
        }
        Ok(())
    }

    /// The fallback: the phone shows an address and a 16-character code, and we dial it.
    pub fn connect_with_code(&self, address: &str, code: &str) {
        let hub = self.clone();
        let (address, code) = (address.trim().to_string(), code.to_string());
        self.set_status(Status::Waiting);
        thread::spawn(move || {
            let with_port = if address.contains(':') { address.clone() } else { format!("{address}:{PHONE_PORT}") };
            let Some(addr) = with_port.to_socket_addrs().ok().and_then(|mut a| a.next()) else {
                return hub.set_status(Status::Failed("That address does not look right.".into()));
            };
            let (id, secret) = from_code(&code);
            match Link::dial(addr, id, &secret, false, Duration::from_secs(4)) {
                Ok(link) => hub.negotiate(link, false),
                Err(_) => hub.set_status(Status::Failed("Could not reach the phone. Same Wi-Fi? Is the pairing code screen open on the phone?".into())),
            }
        });
    }

    /// Runs the hello / allow steps on a fresh, authenticated link and, if all goes well, makes it ready.
    /// `quiet`: a background attempt that must not show an error if it fails (the phone may simply be busy with another link).
    fn negotiate(&self, link: Link, quiet: bool) {
        debug(&format!("{}: link up, waiting for hello", link.peer));
        let fail = |why: &str| {
            debug(&format!("failed: {why}"));
            if !quiet {
                self.set_status(Status::Failed(why.into()));
            }
            link.close();
        };
        link.set_recv_timeout(Some(Duration::from_secs(10)));
        let hello = match link.recv() {
            Ok((ty::HELLO, body)) => serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
            _ => return fail("The phone did not say hello."),
        };
        let phone = hello["name"].as_str().unwrap_or("Phone").to_string();
        let iroh = hello["iroh"].as_str().filter(|k| k.len() == 64).unwrap_or("").to_string();
        let trusted = self.state.lock().unwrap().paired.iter().any(|p| p.id == link.key_id);
        debug(&format!("hello from {phone}, trusted: {trusted}"));
        let welcome = json!({"name": self.name, "trusted": trusted, "iroh": MY_ANYWHERE_ID.get().cloned().unwrap_or_default()}).to_string();
        if link.send(ty::WELCOME, welcome.as_bytes()).is_err() {
            return fail("The phone disconnected.");
        }
        let mut name = phone.clone();
        if !trusted {
            self.set_status(Status::Asking(phone.clone()));
            link.set_recv_timeout(Some(Duration::from_secs(120)));
            match link.recv() {
                Ok((ty::ALLOW, _)) => {}
                Ok((ty::DENY, _)) => {
                    link.close();
                    return self.set_status(Status::Denied(phone));
                }
                _ => return fail("The phone did not answer in time."),
            }
            let (id, secret) = (random::<8>(), random::<32>());
            let body = json!({"id": hex(&id), "secret": B64.encode(secret)}).to_string();
            if link.send(ty::PAIRED, body.as_bytes()).is_err() {
                return fail("The phone disconnected.");
            }
            let mut s = self.state.lock().unwrap();
            let addr = link.peer.ip().to_string();
            s.paired.retain(|p| !(p.addr == addr && p.name == phone)); // pairing the same phone again replaces its old entry
            s.paired.push(Paired { id, secret, name: phone, addr, iroh });
            save(&self.file, &s.paired);
            s.invite = None; // an invite works once
        } else {
            // Remember where the phone is now, so the computer can reach it by itself next time.
            let mut s = self.state.lock().unwrap();
            let ip = link.peer.ip().to_string();
            if let Some(p) = s.paired.iter_mut().find(|p| p.id == link.key_id) {
                name = p.name.clone();
                if !link.peer.ip().is_loopback() {
                    p.addr = ip; // a link through Ferry anywhere comes from 127.0.0.1: keep the Wi-Fi address
                }
                if !iroh.is_empty() {
                    p.iroh = iroh;
                }
            }
            save(&self.file, &s.paired);
        }
        link.set_recv_timeout(None);
        let mut s = self.state.lock().unwrap();
        if let Some(old) = s.ready.replace(Ready { link: Arc::new(link), phone: name.clone() }) {
            old.link.close();
        }
        s.status = Status::Connected(name);
        WELCOMED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

impl State {
    fn secret_for(&self, id: &KeyId) -> Option<Secret> {
        if let Some((iid, secret, until)) = &self.invite {
            if iid == id && Instant::now() < *until {
                return Some(*secret);
            }
        }
        self.paired.iter().find(|p| &p.id == id).map(|p| p.secret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hub on this machine.
    fn local(hub: &Hub) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], hub.port))
    }

    fn temp_home(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ferry-pairing-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// The phone's half of the conversation, as the Android app does it.
    fn phone_dials(hub: &Hub, id: KeyId, secret: &Secret, allow: bool) -> (Link, bool, Option<Value>) {
        let link = Link::dial(local(hub), id, secret, true, Duration::from_secs(2)).unwrap();
        link.send(ty::HELLO, br#"{"name":"Test phone"}"#).unwrap();
        let (kind, body) = link.recv().unwrap();
        assert_eq!(kind, ty::WELCOME);
        let trusted = serde_json::from_slice::<Value>(&body).unwrap()["trusted"].as_bool().unwrap();
        let mut paired = None;
        if !trusted {
            link.send(if allow { ty::ALLOW } else { ty::DENY }, b"").unwrap();
            if allow {
                let (kind, body) = link.recv().unwrap();
                assert_eq!(kind, ty::PAIRED);
                paired = serde_json::from_slice(&body).ok();
            }
        }
        (link, trusted, paired)
    }

    fn wait_ready(hub: &Hub) -> Ready {
        for _ in 0..100 {
            if let Some(r) = hub.take_ready() {
                return r;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("the hub never got a ready phone");
    }

    #[test]
    fn scan_allow_then_reconnect_without_a_qr() {
        let hub = Hub::start(temp_home("flow"), "Work laptop".into()).unwrap();
        let invite = hub.new_invite();
        let (phone, trusted, paired) = phone_dials(&hub, invite.id, &invite.secret, true);
        assert!(!trusted);
        let ready = wait_ready(&hub);
        assert_eq!(ready.phone, "Test phone");
        assert_eq!(hub.status(), Status::Connected("Test phone".into()));
        phone.send(ty::VIDEO, b"frame").unwrap();
        assert_eq!(ready.link.recv().unwrap(), (ty::VIDEO, b"frame".to_vec()));

        // The invite is used up. The long-term secret, saved on both sides, now opens the door.
        assert!(Link::dial(local(&hub), invite.id, &invite.secret, true, Duration::from_secs(2)).and_then(|l| l.recv()).is_err());
        let p = paired.unwrap();
        let (id, secret) = (unhex::<8>(p["id"].as_str().unwrap()).unwrap(), B64.decode(p["secret"].as_str().unwrap()).unwrap().try_into().unwrap());
        let (_again, trusted, _) = phone_dials(&hub, id, &secret, false);
        assert!(trusted, "a paired phone must not be asked again");
        wait_ready(&hub);
    }

    #[test]
    fn dont_allow_means_no_pairing() {
        let home = temp_home("deny");
        let hub = Hub::start(home.clone(), "Work laptop".into()).unwrap();
        let invite = hub.new_invite();
        phone_dials(&hub, invite.id, &invite.secret, false);
        for _ in 0..100 {
            if hub.status() == Status::Denied("Test phone".into()) {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(hub.status(), Status::Denied("Test phone".into()));
        assert!(hub.paired().is_empty() && hub.take_ready().is_none());
    }

    #[test]
    fn an_old_qr_stops_working_when_a_new_one_is_made() {
        let hub = Hub::start(temp_home("old"), "Work laptop".into()).unwrap();
        let old = hub.new_invite();
        let _new = hub.new_invite();
        let link = Link::dial(local(&hub), old.id, &old.secret, true, Duration::from_secs(2));
        assert!(link.and_then(|l| l.recv()).is_err());
    }

    #[test]
    fn pairings_survive_a_restart() {
        let home = temp_home("keep");
        let hub = Hub::start(home.clone(), "Work laptop".into()).unwrap();
        let invite = hub.new_invite();
        phone_dials(&hub, invite.id, &invite.secret, true);
        wait_ready(&hub);
        assert_eq!(load(&home.join("paired.json")).len(), 1);
        assert_eq!(hub.paired()[0].name, "Test phone");
    }
}
