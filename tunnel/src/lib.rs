//! Ferry anywhere: a phone and a computer reach each other by key, over any network (Wi-Fi, mobile data, behind any
//! router), using iroh. iroh tries a direct path first (hole punching) and otherwise passes the traffic through a public
//! relay, which cannot read it. On top of that, Ferry's own encrypted link (`link.rs` / `Link.kt`) runs unchanged: this
//! crate only carries its bytes between two loopback sockets.
//!
//! Phone: `serve` accepts connections from paired computers only and forwards each to Ferry's listener on 127.0.0.1.
//! Computer: `dial` connects to the phone's key and returns a loopback address that `Link::dial` can use as usual.

use iroh::{endpoint::presets, Endpoint, EndpointId, SecretKey};
use std::{
    collections::HashSet,
    io,
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::{io::AsyncWriteExt, net::TcpListener, runtime::Runtime};

pub const ALPN: &[u8] = b"ferry/1";

/// One per process: the runtime that drives iroh, and our endpoint.
pub struct Tunnel {
    rt: Runtime,
    ep: Endpoint,
    /// Keys of the computers allowed in (phone side). Empty: nobody.
    allowed: Arc<Mutex<HashSet<[u8; 32]>>>,
    /// The last connection to each phone (computer side), to tell direct from relayed.
    conns: Mutex<std::collections::HashMap<[u8; 32], iroh::endpoint::Connection>>,
}

static TUNNEL: OnceLock<Tunnel> = OnceLock::new();

fn err(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<[u8; 32]> {
    let s = s.trim();
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Starts the endpoint once (later calls return the same one). `secret` is this device's long-term key: keep it, so
/// the other side can find this device again by the same id.
pub fn start(secret: [u8; 32]) -> io::Result<&'static Tunnel> {
    if let Some(t) = TUNNEL.get() {
        return Ok(t);
    }
    let t = Tunnel::new(secret)?;
    let _ = TUNNEL.set(t);
    Ok(TUNNEL.get().unwrap())
}

/// The endpoint, once `start` has succeeded.
pub fn get() -> Option<&'static Tunnel> {
    TUNNEL.get()
}

/// The id that belongs to a key, known at once without the network (to hand over before the endpoint is up).
pub fn id_of(secret: [u8; 32]) -> String {
    hex(SecretKey::from_bytes(&secret).public().as_bytes())
}

/// A new random long-term key.
pub fn new_secret() -> [u8; 32] {
    SecretKey::generate().to_bytes()
}

impl Tunnel {
    fn new(secret: [u8; 32]) -> io::Result<Tunnel> {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
        let ep = rt.block_on(async {
            Endpoint::builder(presets::N0).secret_key(SecretKey::from_bytes(&secret)).alpns(vec![ALPN.to_vec()]).bind().await
        });
        let ep = ep.map_err(err)?;
        // Until it has a relay home its address is not published and nobody can find it by id. Offline is fine: it keeps trying.
        let _ = rt.block_on(async { tokio::time::timeout(Duration::from_secs(5), ep.online()).await });
        Ok(Tunnel { ep, rt, allowed: Arc::new(Mutex::new(HashSet::new())), conns: Mutex::default() })
    }

    /// This device's id (64 hex characters), to hand to the other side over the already-trusted link.
    pub fn id(&self) -> String {
        hex(self.ep.id().as_bytes())
    }

    /// Tell iroh the network changed (Wi-Fi to mobile data and back). Android cannot be watched from Rust, so the app
    /// calls this from its network callback; without it the endpoint keeps using a dead network.
    pub fn network_changed(&self) {
        let ep = self.ep.clone();
        self.rt.spawn(async move { ep.network_change().await });
    }

    /// Phone side: who may connect (computer ids in hex). Replaces the previous list.
    pub fn set_allowed(&self, ids: &[String]) {
        *self.allowed.lock().unwrap() = ids.iter().filter_map(|s| unhex(s)).collect();
    }

    /// Phone side: accept paired computers and forward each connection to 127.0.0.1:`port`. Runs in the background.
    pub fn serve(&self, port: u16) {
        let ep = self.ep.clone();
        let allowed = self.allowed.clone();
        self.rt.spawn(async move {
            while let Some(incoming) = ep.accept().await {
                let allowed = allowed.clone();
                tokio::spawn(async move {
                    let Ok(conn) = incoming.await else { return };
                    if !allowed.lock().unwrap().contains(conn.remote_id().as_bytes()) {
                        conn.close(1u8.into(), b"not paired");
                        return;
                    }
                    // One Ferry link per stream; a computer may open a new one after a drop on the same connection.
                    while let Ok((send, recv)) = conn.accept_bi().await {
                        tokio::spawn(async move {
                            let Ok(tcp) = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await else { return };
                            bridge(tcp, send, recv).await;
                        });
                    }
                });
            }
        });
    }

    /// Computer side: reach the phone with this id and return a loopback address; the first connection to it is carried
    /// to the phone's Ferry listener. Waits up to `timeout` for the phone to be found.
    pub fn dial(&self, phone: &str, timeout: Duration) -> io::Result<SocketAddr> {
        let key = unhex(phone).ok_or_else(|| err("bad phone id"))?;
        let id = EndpointId::from_bytes(&key).map_err(err)?;
        let ep = self.ep.clone();
        self.rt.block_on(async move {
            let conn = tokio::time::timeout(timeout, ep.connect(id, ALPN)).await.map_err(|_| err("phone not found in time"))?.map_err(err)?;
            self.conns.lock().unwrap().insert(key, conn.clone());
            let (send, recv) = conn.open_bi().await.map_err(err)?;
            let local = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
            let addr = local.local_addr()?;
            tokio::spawn(async move {
                let accepted = tokio::time::timeout(Duration::from_secs(10), local.accept()).await;
                if let Ok(Ok((tcp, _))) = accepted {
                    bridge(tcp, send, recv).await;
                }
                drop(conn);
            });
            Ok(addr)
        })
    }

    /// "direct" or "relay" for the phone with this id while connected; for the connection line.
    pub fn path(&self, phone: &str) -> Option<&'static str> {
        let conns = self.conns.lock().unwrap();
        let conn = conns.get(&unhex(phone)?)?;
        let paths = conn.paths();
        let selected = paths.iter().find(|p| p.is_selected())?;
        Some(if selected.is_ip() { "direct" } else { "relay" })
    }
}

/// Copies both ways until either side ends.
async fn bridge(tcp: tokio::net::TcpStream, mut send: iroh::endpoint::SendStream, mut recv: iroh::endpoint::RecvStream) {
    let _ = tcp.set_nodelay(true);
    let (mut tr, mut tw) = tcp.into_split();
    let up = async {
        let _ = tokio::io::copy(&mut tr, &mut send).await;
        let _ = send.finish();
    };
    let down = async {
        let _ = tokio::io::copy(&mut recv, &mut tw).await;
        let _ = tw.shutdown().await;
    };
    tokio::join!(up, down);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// A "phone" and a "computer" endpoint in one process: bytes go both ways, and a stranger is turned away.
    #[test]
    fn carries_bytes_both_ways_and_only_for_paired() {
        let phone = Tunnel::new(new_secret()).unwrap();
        let computer = Tunnel::new(new_secret()).unwrap();
        let stranger = Tunnel::new(new_secret()).unwrap();
        let echo = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = echo.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = echo.accept().unwrap();
            let mut b = [0u8; 5];
            s.read_exact(&mut b).unwrap();
            s.write_all(&b).unwrap();
        });
        phone.set_allowed(&[computer.id()]);
        phone.serve(port);
        let addr = computer.dial(&phone.id(), Duration::from_secs(20)).unwrap();
        let mut c = std::net::TcpStream::connect(addr).unwrap();
        c.write_all(b"hello").unwrap();
        let mut b = [0u8; 5];
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        c.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"hello");
        println!("path: {:?}", computer.path(&phone.id()));

        // The stranger may get a loopback address, but nothing ever comes back through it.
        if let Ok(addr) = stranger.dial(&phone.id(), Duration::from_secs(10)) {
            let mut c = std::net::TcpStream::connect(addr).unwrap();
            c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let _ = c.write_all(b"hello");
            let mut b = [0u8; 5];
            assert!(c.read_exact(&mut b).is_err());
        }
        assert_eq!(unhex(&phone.id()).map(|b| hex(&b)), Some(phone.id()));
    }
}

/// The phone app's entry points (see `Tunnel.kt`).
#[cfg(target_os = "android")]
mod android {
    use jni::{
        objects::{JClass, JObject, JString},
        sys::{jint, jstring},
        JNIEnv,
    };

    #[no_mangle]
    pub extern "system" fn Java_com_ferry_app_Tunnel_nativeStart<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, ctx: JObject<'l>, secret: JString<'l>, port: jint) -> jstring {
        let result = (|| -> Result<String, String> {
            if super::TUNNEL.get().is_none() {
                // iroh reads the phone's DNS servers through Java; it needs the VM and the app context for the whole run.
                let vm = env.get_java_vm().map_err(|e| e.to_string())?;
                let ctx = env.new_global_ref(ctx).map_err(|e| e.to_string())?;
                let raw = ctx.as_obj().as_raw();
                std::mem::forget(ctx);
                unsafe { iroh::dns::install_android_jni_context(vm.get_java_vm_pointer() as *mut _, raw as *mut _) };
            }
            let hex: String = env.get_string(&secret).map_err(|e| e.to_string())?.into();
            let key = super::unhex(&hex).ok_or("bad key")?;
            let t = super::start(key).map_err(|e| e.to_string())?;
            t.serve(port as u16);
            Ok(t.id())
        })();
        match result {
            Ok(id) => env.new_string(id).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut()),
            Err(e) => {
                let _ = env.throw_new("java/lang/RuntimeException", e);
                std::ptr::null_mut()
            }
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_com_ferry_app_Tunnel_nativeId<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, secret: JString<'l>) -> jstring {
        let hex: String = env.get_string(&secret).map(String::from).unwrap_or_default();
        let id = super::unhex(&hex).map(super::id_of).unwrap_or_default();
        env.new_string(id).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
    }

    #[no_mangle]
    pub extern "system" fn Java_com_ferry_app_Tunnel_nativeNetworkChanged<'l>(_: JNIEnv<'l>, _: JClass<'l>) {
        if let Some(t) = super::TUNNEL.get() {
            t.network_changed();
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_com_ferry_app_Tunnel_nativeAllow<'l>(mut env: JNIEnv<'l>, _: JClass<'l>, ids: JString<'l>) {
        let Ok(csv) = env.get_string(&ids).map(String::from) else { return };
        if let Some(t) = super::TUNNEL.get() {
            t.set_allowed(&csv.split(',').filter(|s| !s.is_empty()).map(String::from).collect::<Vec<_>>());
        }
    }
}
