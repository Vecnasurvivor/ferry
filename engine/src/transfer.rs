//! Clipboard text and files between the computer and the phone, over the encrypted link (frame types FILE, FILE_DATA, CLIP).
//! These frames only exist between you and your phone: agents have no tool that can send them (see `agents::plan`).
//!
//! A file goes like this (the same on both sides, the phone has `Transfers.kt`):
//!   sender   FILE {"t":"offer","id","name","size"}
//!   receiver FILE {"t":"accept","id"}  or  {"t":"reject","id","why"}
//!   sender   FILE_DATA = 4-byte id, then up to CHUNK bytes, again and again (never the whole file in memory)
//!   sender   FILE {"t":"end","id","sha256"}
//!   receiver FILE {"t":"done","id","ok":true}  or  {"t":"done","id","ok":false,"why"}
//! The receiver checks the length and the SHA-256 before it says ok. Ids are even when the computer starts a transfer, odd
//! when the phone does, so the two never collide.

use crate::link::{ty, Link};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::Duration,
};

pub const CHUNK: usize = 48 * 1024;
/// Biggest file we move. The phone and the computer both say so plainly instead of failing half way.
pub const MAX_FILE: u64 = 2 << 30;

pub fn size_text(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1048575 => format!("{} KB", n / 1024),
        1048576..=1073741823 => format!("{:.1} MB", n as f64 / 1048576.0),
        _ => format!("{:.1} GB", n as f64 / 1073741824.0),
    }
}

/// A name that is safe to create in a folder: no folders in it, no odd characters, never empty.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    let clean = clean.trim().trim_start_matches('.').to_string();
    if clean.is_empty() { "file".into() } else { clean.chars().take(120).collect() }
}

/// `dir/name`, or `dir/name (1).ext`, `(2)`… if that exists. Nothing is ever overwritten.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let name = safe_name(name);
    let first = dir.join(&name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name.as_str(), ""),
    };
    (1..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap()
}

/// What the receiving end keeps while a file arrives. Pure logic on any `Write`, so it is tested without a phone.
pub struct Receiving<W: Write> {
    out: W,
    size: u64,
    written: u64,
    hash: Sha256,
}

impl<W: Write> Receiving<W> {
    pub fn new(out: W, size: u64) -> Self {
        Receiving { out, size, written: 0, hash: Sha256::new() }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<(), String> {
        if self.written + chunk.len() as u64 > self.size {
            return Err("More data arrived than the file said.".into());
        }
        self.out.write_all(chunk).map_err(|e| write_error(&e))?;
        self.hash.update(chunk);
        self.written += chunk.len() as u64;
        Ok(())
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    /// The sender says it is finished: the length and the checksum must both match.
    pub fn finish(mut self, sha256_hex: &str) -> Result<(), String> {
        if self.written != self.size {
            return Err(format!("The file is incomplete ({} of {}).", size_text(self.written), size_text(self.size)));
        }
        let got = crate::hex(&self.hash.finalize());
        if !got.eq_ignore_ascii_case(sha256_hex) {
            return Err("The file arrived damaged (checksum differs).".into());
        }
        self.out.flush().map_err(|e| write_error(&e))
    }
}

fn write_error(e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::StorageFull {
        "Not enough space on this computer".into()
    } else {
        format!("Could not save the file ({e})")
    }
}

/// Reads `src` in chunks, calling `send` for each, and returns the SHA-256 and the length. Never holds more than one chunk.
pub fn stream_chunks(mut src: impl Read, mut send: impl FnMut(&[u8]) -> Result<(), String>) -> Result<(String, u64), String> {
    let (mut hash, mut total) = (Sha256::new(), 0u64);
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = src.read(&mut buf).map_err(|e| format!("Could not read the file ({e})"))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        total += n as u64;
        send(&buf[..n])?;
    }
    Ok((crate::hex(&hash.finalize()), total))
}

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Active,
    Done,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Transfer {
    pub id: u32,
    pub name: String,
    pub size: u64,
    pub done: u64,
    pub to_phone: bool,
    pub state: State,
    /// Where it came from (to retry) or where it was saved.
    pub path: PathBuf,
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub text: String,
    pub from_phone: bool,
    pub at: u64,
}

struct Incoming {
    rx: Receiving<File>,
    path: PathBuf,
}

#[derive(Default)]
struct St {
    transfers: Vec<Transfer>,
    clips: Vec<Clip>,
    incoming: HashMap<u32, Incoming>,
    waiting: HashMap<u32, mpsc::Sender<Value>>,
    /// Text the phone just sent that the window has not yet put on the computer's clipboard.
    fresh_from_phone: Option<String>,
    /// The last text the phone sent by itself (auto-send), so copying it here is not sent straight back.
    auto_from_phone: Option<String>,
    notice: String,
}

struct Inner {
    /// Where files from the phone are saved (Downloads/Ferry).
    dir: PathBuf,
    /// Clipboard history file, kept on this computer only.
    history: PathBuf,
    link: Mutex<Option<Arc<Link>>>,
    st: Mutex<St>,
    next: AtomicU32,
}

#[derive(Clone)]
pub struct Files(Arc<Inner>);

pub fn downloads_dir() -> PathBuf {
    crate::user_home().join("Downloads").join("Ferry")
}

impl Files {
    pub fn new(home: &Path, dir: PathBuf) -> Files {
        let history = home.join("clipboard.json");
        let clips = fs::read_to_string(&history)
            .ok()
            .and_then(|t| serde_json::from_str::<Vec<Value>>(&t).ok())
            .map(|v| v.iter().filter_map(|c| Some(Clip { text: c["text"].as_str()?.into(), from_phone: c["from_phone"].as_bool()?, at: c["at"].as_u64()? })).collect())
            .unwrap_or_default();
        Files(Arc::new(Inner { dir, history, link: Mutex::new(None), st: Mutex::new(St { clips, ..Default::default() }), next: AtomicU32::new(1) }))
    }

    pub fn dir(&self) -> &Path {
        &self.0.dir
    }

    fn link(&self) -> Result<Arc<Link>, String> {
        self.0.link.lock().unwrap().clone().ok_or_else(|| "No phone is connected over Wi-Fi. Open Ferry on the phone, on the same network.".to_string())
    }

    pub fn connected(&self) -> bool {
        self.0.link.lock().unwrap().is_some()
    }

    /// The desktop calls this when a phone link goes up or ends. An ended link fails every transfer that was running.
    pub fn set_link(&self, link: Option<Arc<Link>>) {
        let gone = link.is_none();
        *self.0.link.lock().unwrap() = link;
        if gone {
            let mut st = self.0.st.lock().unwrap();
            for (_, inc) in st.incoming.drain() {
                let _ = fs::remove_file(&inc.path);
            }
            for t in st.transfers.iter_mut().filter(|t| t.state == State::Active) {
                t.state = State::Failed("The phone disconnected".into());
            }
            st.waiting.clear(); // senders waiting for an answer give up
        }
    }

    pub fn transfers(&self) -> Vec<Transfer> {
        self.0.st.lock().unwrap().transfers.clone()
    }

    pub fn clips(&self) -> Vec<Clip> {
        self.0.st.lock().unwrap().clips.clone()
    }

    pub fn notice(&self) -> String {
        self.0.st.lock().unwrap().notice.clone()
    }

    fn say(&self, text: impl Into<String>) {
        self.0.st.lock().unwrap().notice = text.into();
    }

    /// Text the phone sent since the last call (the window puts it on your clipboard if the direction allows).
    pub fn take_fresh_from_phone(&self) -> Option<String> {
        self.0.st.lock().unwrap().fresh_from_phone.take()
    }

    pub fn clear_history(&self) {
        self.0.st.lock().unwrap().clips.clear();
        let _ = fs::remove_file(&self.0.history);
    }

    pub fn clear_finished(&self) {
        self.0.st.lock().unwrap().transfers.retain(|t| t.state == State::Active);
    }

    fn remember(&self, text: &str, from_phone: bool) {
        let mut st = self.0.st.lock().unwrap();
        st.clips.retain(|c| c.text != text);
        st.clips.insert(0, Clip { text: text.into(), from_phone, at: crate::now_secs() });
        st.clips.truncate(30);
        let json: Vec<Value> = st.clips.iter().map(|c| json!({"text": c.text, "from_phone": c.from_phone, "at": c.at})).collect();
        let _ = fs::write(&self.0.history, Value::Array(json).to_string());
    }

    // ---- Clipboard ----

    /// Puts text on the phone's clipboard. With `paste`, it is also pasted into the field that has the cursor.
    pub fn send_clip(&self, text: &str, paste: bool) -> Result<(), String> {
        if text.is_empty() {
            return Err("There is no text to send.".into());
        }
        self.link()?.send(ty::CLIP, json!({"text": text, "paste": paste}).to_string().as_bytes()).map_err(|_| "The phone did not answer.".to_string())?;
        self.remember(text, false);
        self.say(if paste { "Sent to the phone and pasted." } else { "Sent to the phone's clipboard." });
        Ok(())
    }

    /// True when this is the text the phone just sent by itself.
    pub fn was_auto_from_phone(&self, text: &str) -> bool {
        self.0.st.lock().unwrap().auto_from_phone.as_deref() == Some(text)
    }

    /// Tells the phone whether "Send what I copy" is on, so it sends its own copies too.
    pub fn tell_auto(&self, on: bool) -> Result<(), String> {
        self.link()?.send(ty::CLIP, json!({"auto": on}).to_string().as_bytes()).map_err(|_| "The phone did not answer.".to_string())
    }

    /// For auto-send: puts text on the phone's clipboard and keeps no history, since anything you copy may be a password.
    pub fn mirror_clip(&self, text: &str) -> Result<(), String> {
        self.link()?.send(ty::CLIP, json!({"text": text, "paste": false}).to_string().as_bytes()).map_err(|_| "The phone did not answer.".to_string())
    }

    /// Asks the phone for its clipboard. Android 10 and later only lets an app read the clipboard while it is in front,
    /// so the phone may need a tap; the answer arrives as a CLIP frame.
    pub fn ask_phone_clip(&self) -> Result<(), String> {
        self.link()?.send(ty::CLIP, json!({"get": true}).to_string().as_bytes()).map_err(|_| "The phone did not answer.".to_string())?;
        self.say("Asked the phone. Android only lets Ferry read the clipboard while Ferry is open on the phone: if nothing arrives, open Ferry there and tap Send clipboard to computer.");
        Ok(())
    }

    // ---- Sending a file ----

    /// Starts sending a file to the phone on its own thread. The Transfers list shows how it goes.
    pub fn send_file(&self, path: &Path) -> Result<u32, String> {
        let link = self.link()?;
        let meta = fs::metadata(path).map_err(|_| "Could not open that file.".to_string())?;
        if !meta.is_file() {
            return Err("Only files can be sent, not folders.".into());
        }
        let name = safe_name(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let id = self.0.next.fetch_add(1, Ordering::Relaxed) * 2;
        let (tx, rx) = mpsc::channel();
        {
            let mut st = self.0.st.lock().unwrap();
            st.transfers.insert(0, Transfer { id, name: name.clone(), size: meta.len(), done: 0, to_phone: true, state: State::Active, path: path.to_path_buf() });
            if meta.len() > MAX_FILE {
                st.transfers[0].state = State::Failed(format!("Too big: Ferry moves files up to {}.", size_text(MAX_FILE)));
                return Ok(id);
            }
            st.waiting.insert(id, tx);
        }
        let (me, path) = (self.clone(), path.to_path_buf());
        thread::spawn(move || {
            let result = me.upload(&link, id, &name, &path, meta.len(), &rx);
            me.finish(id, result);
        });
        Ok(id)
    }

    fn upload(&self, link: &Link, id: u32, name: &str, path: &Path, size: u64, answers: &mpsc::Receiver<Value>) -> Result<(), String> {
        let ctl = |v: Value| link.send(ty::FILE, v.to_string().as_bytes()).map_err(|_| "The phone disconnected".to_string());
        ctl(json!({"t": "offer", "id": id, "name": name, "size": size}))?;
        // The phone may be asking its owner first, so wait a good while.
        let reply = answers.recv_timeout(Duration::from_secs(120)).map_err(|_| "The phone did not answer".to_string())?;
        if reply["t"] == "reject" {
            return Err(reply["why"].as_str().unwrap_or("The phone said no").to_string());
        }
        let file = File::open(path).map_err(|_| "Could not open the file".to_string())?;
        let (sha, _) = stream_chunks(file, |chunk| {
            let mut frame = id.to_be_bytes().to_vec();
            frame.extend(chunk);
            link.send(ty::FILE_DATA, &frame).map_err(|_| "The phone disconnected".to_string())?;
            let mut st = self.0.st.lock().unwrap();
            if let Some(t) = st.transfers.iter_mut().find(|t| t.id == id) {
                t.done += chunk.len() as u64;
                if t.state != State::Active {
                    return Err("Cancelled".into());
                }
            }
            Ok(())
        })?;
        ctl(json!({"t": "end", "id": id, "sha256": sha}))?;
        let done = answers.recv_timeout(Duration::from_secs(60)).map_err(|_| "The phone did not confirm".to_string())?;
        if done["ok"].as_bool() == Some(true) {
            Ok(())
        } else {
            Err(done["why"].as_str().unwrap_or("The phone could not save it").to_string())
        }
    }

    fn finish(&self, id: u32, result: Result<(), String>) {
        let mut st = self.0.st.lock().unwrap();
        st.waiting.remove(&id);
        if let Some(t) = st.transfers.iter_mut().find(|t| t.id == id) {
            if t.state == State::Active {
                t.state = match result {
                    Ok(()) => {
                        t.done = t.size;
                        State::Done
                    }
                    Err(e) => State::Failed(e),
                };
            }
        }
    }

    /// Stops a running transfer (sender side: it stops sending; receiver side: the partial file is removed).
    pub fn cancel(&self, id: u32) {
        let mut st = self.0.st.lock().unwrap();
        if let Some(t) = st.transfers.iter_mut().find(|t| t.id == id && t.state == State::Active) {
            t.state = State::Failed("Cancelled".into());
        }
        if let Some(inc) = st.incoming.remove(&id) {
            let _ = fs::remove_file(inc.path);
        }
        drop(st);
        if let Ok(link) = self.link() {
            let _ = link.send(ty::FILE, json!({"t": "cancel", "id": id}).to_string().as_bytes());
        }
    }

    /// Sends a failed file again.
    pub fn retry(&self, id: u32) -> Result<u32, String> {
        let path = {
            let mut st = self.0.st.lock().unwrap();
            let i = st.transfers.iter().position(|t| t.id == id && t.to_phone && matches!(t.state, State::Failed(_))).ok_or("Nothing to retry.")?;
            st.transfers.remove(i).path
        };
        self.send_file(&path)
    }

    // ---- Frames from the phone ----

    /// Handles FILE, FILE_DATA and CLIP frames. Anything else is ignored.
    pub fn on_frame(&self, kind: u8, body: &[u8]) {
        match kind {
            ty::FILE => {
                if let Ok(v) = serde_json::from_slice::<Value>(body) {
                    self.on_file(&v);
                }
            }
            ty::FILE_DATA => self.on_data(body),
            ty::CLIP => {
                let Ok(v) = serde_json::from_slice::<Value>(body) else { return };
                if let Some(text) = v["text"].as_str().map(String::from) {
                    if !text.is_empty() {
                        if v["auto"] == true {
                            // Anything you copy may be a password: auto-sent text is put on the clipboard, never kept in the history.
                            self.0.st.lock().unwrap().auto_from_phone = Some(text.clone());
                        } else {
                            self.remember(&text, true);
                        }
                        self.0.st.lock().unwrap().fresh_from_phone = Some(text);
                    }
                }
            }
            _ => {}
        }
    }

    fn reply(&self, v: Value) {
        if let Ok(l) = self.link() {
            let _ = l.send(ty::FILE, v.to_string().as_bytes());
        }
    }

    fn on_file(&self, v: &Value) {
        let Some(id) = v["id"].as_u64().map(|i| i as u32) else { return };
        match v["t"].as_str().unwrap_or("") {
            // The phone wants to send us a file.
            "offer" => {
                let (name, size) = (v["name"].as_str().unwrap_or("file").to_string(), v["size"].as_u64().unwrap_or(0));
                let reject = |why: &str| self.reply(json!({"t": "reject", "id": id, "why": why}));
                if size > MAX_FILE {
                    return reject(&format!("Too big: Ferry moves files up to {}.", size_text(MAX_FILE)));
                }
                let path = unique_path(&self.0.dir, &name);
                let opened = fs::create_dir_all(&self.0.dir).and_then(|_| File::create(&path));
                match opened {
                    Ok(f) => {
                        let mut st = self.0.st.lock().unwrap();
                        st.transfers.insert(0, Transfer { id, name: safe_name(&name), size, done: 0, to_phone: false, state: State::Active, path: path.clone() });
                        st.incoming.insert(id, Incoming { rx: Receiving::new(f, size), path });
                        drop(st);
                        self.reply(json!({"t": "accept", "id": id}));
                    }
                    Err(e) => reject(&write_error(&e)),
                }
            }
            "end" => {
                let inc = self.0.st.lock().unwrap().incoming.remove(&id);
                let Some(inc) = inc else { return };
                let result = inc.rx.finish(v["sha256"].as_str().unwrap_or(""));
                if result.is_err() {
                    let _ = fs::remove_file(&inc.path);
                }
                self.reply(match &result {
                    Ok(()) => json!({"t": "done", "id": id, "ok": true}),
                    Err(why) => json!({"t": "done", "id": id, "ok": false, "why": why}),
                });
                self.finish(id, result);
            }
            "cancel" => {
                let mut st = self.0.st.lock().unwrap();
                if let Some(inc) = st.incoming.remove(&id) {
                    let _ = fs::remove_file(inc.path);
                }
                if let Some(t) = st.transfers.iter_mut().find(|t| t.id == id && t.state == State::Active) {
                    t.state = State::Failed("Cancelled".into());
                }
            }
            // Answers to a file we are sending.
            "accept" | "reject" | "done" => {
                if let Some(tx) = self.0.st.lock().unwrap().waiting.get(&id) {
                    let _ = tx.send(v.clone());
                }
            }
            _ => {}
        }
    }

    fn on_data(&self, body: &[u8]) {
        let Some((idb, chunk)) = body.split_first_chunk::<4>() else { return };
        let id = u32::from_be_bytes(*idb);
        let mut st = self.0.st.lock().unwrap();
        let Some(inc) = st.incoming.get_mut(&id) else { return };
        let outcome = inc.rx.push(chunk).map(|_| inc.rx.written());
        match outcome {
            Ok(written) => {
                if let Some(t) = st.transfers.iter_mut().find(|t| t.id == id) {
                    t.done = written;
                }
            }
            Err(why) => {
                if let Some(inc) = st.incoming.remove(&id) {
                    let _ = fs::remove_file(inc.path);
                }
                if let Some(t) = st.transfers.iter_mut().find(|t| t.id == id) {
                    t.state = State::Failed(why.clone());
                }
                drop(st);
                self.reply(json!({"t": "done", "id": id, "ok": false, "why": why}));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::random;
    use std::{io::Cursor, net::TcpListener};

    fn sha(data: &[u8]) -> String {
        crate::hex(&Sha256::digest(data))
    }

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ferry-transfer-{tag}-{}", hex8()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn hex8() -> String {
        crate::hex(&random::<4>())
    }

    #[test]
    fn a_big_file_goes_in_small_chunks_and_checks_out() {
        let data: Vec<u8> = (0..(CHUNK * 5 + 123)).map(|i| (i * 7) as u8).collect();
        let mut rx = Receiving::new(Vec::new(), data.len() as u64);
        let mut biggest = 0;
        let (digest, total) = stream_chunks(Cursor::new(&data), |c| {
            biggest = biggest.max(c.len());
            rx.push(c)
        })
        .unwrap();
        assert_eq!(total, data.len() as u64);
        assert!(biggest <= CHUNK, "never more than one chunk at a time");
        assert_eq!(digest, sha(&data));
        let out = std::mem::take(&mut rx.out);
        rx.out = Vec::new();
        assert_eq!(out, data);
        rx.written = total;
        rx.finish(&digest).unwrap();
    }

    #[test]
    fn a_short_or_damaged_file_is_refused() {
        let mut short = Receiving::new(Vec::new(), 10);
        short.push(b"12345").unwrap();
        assert!(short.finish(&sha(b"12345")).unwrap_err().contains("incomplete"));
        let mut bad = Receiving::new(Vec::new(), 5);
        bad.push(b"abcde").unwrap();
        assert!(bad.finish(&sha(b"abcdX")).unwrap_err().contains("damaged"));
        let mut long = Receiving::new(Vec::new(), 3);
        assert!(long.push(b"abcd").is_err(), "more than the offered size");
    }

    #[test]
    fn names_are_safe_and_never_overwrite() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("C:\\x\\a:b.txt"), "a_b.txt");
        assert_eq!(safe_name("..."), "file");
        let d = temp("names");
        assert_eq!(unique_path(&d, "a.txt"), d.join("a.txt"));
        fs::write(d.join("a.txt"), "x").unwrap();
        assert_eq!(unique_path(&d, "a.txt"), d.join("a (1).txt"));
        fs::write(d.join("a (1).txt"), "x").unwrap();
        assert_eq!(unique_path(&d, "a.txt"), d.join("a (2).txt"));
        let _ = fs::remove_dir_all(d);
    }

    /// Two real encrypted links on this machine: a computer `Files` and a fake phone that follows the same protocol.
    fn linked() -> (Files, Arc<Link>, PathBuf) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let id = [3u8; 8];
        let comp = thread::spawn(move || Link::accept(l.accept().unwrap().0, &move |k| (k == &id).then_some([9u8; 32]), false).unwrap());
        let phone = Link::dial(addr, id, &[9u8; 32], true, Duration::from_secs(2)).unwrap();
        let comp = Arc::new(comp.join().unwrap());
        let dir = temp("link");
        let files = Files::new(&dir, dir.join("Ferry"));
        files.set_link(Some(comp.clone()));
        let files2 = files.clone();
        thread::spawn(move || {
            while let Ok((t, b)) = comp.recv() {
                files2.on_frame(t, &b);
            }
        });
        (files, Arc::new(phone), dir)
    }

    fn wait(files: &Files, f: impl Fn(&[Transfer]) -> bool) {
        for _ in 0..200 {
            if f(&files.transfers()) {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
        panic!("timed out: {:?}", files.transfers());
    }

    #[test]
    fn a_file_goes_to_the_phone_and_back_over_the_link() {
        let (files, phone, dir) = linked();
        let data: Vec<u8> = (0..CHUNK * 3 + 5).map(|i| (i % 251) as u8).collect();
        let src = dir.join("hello.bin");
        fs::write(&src, &data).unwrap();
        files.send_file(&src).unwrap();

        // The fake phone: accept, collect, check, confirm.
        let got;
        let (mut rx, mut id) = (None::<Receiving<Vec<u8>>>, 0);
        loop {
            let (t, b) = phone.recv().unwrap();
            if t == ty::FILE {
                let v: Value = serde_json::from_slice(&b).unwrap();
                match v["t"].as_str().unwrap() {
                    "offer" => {
                        id = v["id"].as_u64().unwrap() as u32;
                        assert_eq!(v["name"], "hello.bin");
                        rx = Some(Receiving::new(Vec::new(), v["size"].as_u64().unwrap()));
                        phone.send(ty::FILE, json!({"t": "accept", "id": id}).to_string().as_bytes()).unwrap();
                    }
                    "end" => {
                        let r = rx.take().unwrap();
                        got = r.out.clone();
                        r.finish(v["sha256"].as_str().unwrap()).unwrap();
                        phone.send(ty::FILE, json!({"t": "done", "id": id, "ok": true}).to_string().as_bytes()).unwrap();
                        break;
                    }
                    _ => {}
                }
            } else if t == ty::FILE_DATA {
                assert_eq!(&b[..4], &id.to_be_bytes());
                rx.as_mut().unwrap().push(&b[4..]).unwrap();
            }
        }
        assert_eq!(got, data);
        wait(&files, |t| t[0].state == State::Done);

        // And a file from the phone to the computer.
        let pdata = b"from the phone".repeat(5000);
        let pid = 7u32;
        phone.send(ty::FILE, json!({"t": "offer", "id": pid, "name": "../pic.jpg", "size": pdata.len()}).to_string().as_bytes()).unwrap();
        let (t, b) = phone.recv().unwrap();
        assert_eq!(t, ty::FILE);
        assert_eq!(serde_json::from_slice::<Value>(&b).unwrap()["t"], "accept");
        let (digest, _) = stream_chunks(Cursor::new(&pdata), |c| {
            let mut f = pid.to_be_bytes().to_vec();
            f.extend(c);
            phone.send(ty::FILE_DATA, &f).map_err(|e| e.to_string())
        })
        .unwrap();
        phone.send(ty::FILE, json!({"t": "end", "id": pid, "sha256": digest}).to_string().as_bytes()).unwrap();
        let (_, b) = phone.recv().unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&b).unwrap()["ok"], true);
        assert_eq!(fs::read(files.dir().join("pic.jpg")).unwrap(), pdata, "saved under a safe name in the Ferry folder");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_phone_can_say_no_and_the_row_shows_why() {
        let (files, phone, dir) = linked();
        let src = dir.join("big.txt");
        fs::write(&src, "x").unwrap();
        files.send_file(&src).unwrap();
        let (_, b) = phone.recv().unwrap();
        let id = serde_json::from_slice::<Value>(&b).unwrap()["id"].clone();
        phone.send(ty::FILE, json!({"t": "reject", "id": id, "why": "Not enough space on this phone"}).to_string().as_bytes()).unwrap();
        wait(&files, |t| matches!(&t[0].state, State::Failed(w) if w == "Not enough space on this phone"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn text_the_phone_sends_by_itself_is_not_kept_and_not_sent_back() {
        let (files, phone, dir) = linked();
        phone.send(ty::CLIP, json!({"text": "maybe a password", "auto": true}).to_string().as_bytes()).unwrap();
        for _ in 0..100 {
            if files.was_auto_from_phone("maybe a password") {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(files.take_fresh_from_phone().as_deref(), Some("maybe a password"));
        assert!(files.clips().is_empty(), "auto-sent text must not be written to the history");
        assert!(!files.was_auto_from_phone("other"));
        files.tell_auto(true).unwrap();
        let (t, b) = phone.recv().unwrap();
        assert_eq!((t, serde_json::from_slice::<Value>(&b).unwrap()["auto"].as_bool()), (ty::CLIP, Some(true)));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn clipboard_goes_both_ways_and_history_is_kept_and_cleared() {
        let (files, phone, dir) = linked();
        files.send_clip("hello phone", true).unwrap();
        let (t, b) = phone.recv().unwrap();
        assert_eq!(t, ty::CLIP);
        let v: Value = serde_json::from_slice(&b).unwrap();
        assert_eq!((v["text"].as_str(), v["paste"].as_bool()), (Some("hello phone"), Some(true)));
        phone.send(ty::CLIP, json!({"text": "table for two"}).to_string().as_bytes()).unwrap();
        for _ in 0..100 {
            if files.clips().len() == 2 {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(files.take_fresh_from_phone().as_deref(), Some("table for two"));
        assert!(files.clips()[0].from_phone);
        assert_eq!(Files::new(&dir, dir.join("Ferry")).clips().len(), 2, "history is read back from this computer's file");
        files.clear_history();
        assert!(files.clips().is_empty() && Files::new(&dir, dir.join("Ferry")).clips().is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_dropped_link_fails_running_transfers() {
        let (files, phone, dir) = linked();
        let src = dir.join("a.txt");
        fs::write(&src, "x").unwrap();
        files.send_file(&src).unwrap();
        let _ = phone.recv().unwrap(); // the offer, never answered
        files.set_link(None);
        wait(&files, |t| matches!(t[0].state, State::Failed(_)));
        let _ = fs::remove_dir_all(dir);
    }
}
