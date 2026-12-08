//! Agents on the encrypted link.
//!
//! The desktop app is the hub. It holds the encrypted [`Link`] to the phone. An MCP server (`ferry`, started by Claude Code or
//! Codex) is a separate process: it talks to the hub over a small local socket on 127.0.0.1, one line of JSON per message:
//!   client: {"t":"hello","token":"..","name":"claude-code"}      hub: {"t":"ok"}
//!   client: {"t":"call","id":1,"tool":"phone_tap","args":{..}}    hub: {"t":"res","id":1,"ok":true,"text":".."}
//! The token sits in `agent.json` in the Ferry folder (readable only by you), so other users on this computer cannot use it.
//! An agent registered with `ferry agent add` also sends its own token as "agent_token" in the hello, and gets only the
//! permissions it was registered with (see `registry`).
//! The hub forwards each call to the phone WITHOUT `"who":"you"`, so the phone applies every guard and rule to it.
//! If no hub is running, [`Remote`] hands the call to its fallback phone, which by default only says there is no link.

use crate::link::{random, ty, Link};
use crate::phone::{Phone, Res};
use crate::registry;
use crate::mcp::{int, string};
use crate::{hex, now_secs};
use base64::Engine as _;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// How long the outline shows before the action runs.
const OUTLINE: Duration = Duration::from_millis(700);

/// The agent-only link: how often we ping the phone, and how long a silent link lasts before we call it dead.
const PING_EVERY: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5_000 });
const DEAD_AFTER: Duration = Duration::from_millis(if cfg!(test) { 1_000 } else { 20_000 });
/// A call made while the link is briefly gone (Wi-Fi dip, app just restarted) waits this long for it to come back.
const WAIT_FOR_LINK: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 15_000 });
/// The same for the agent's side while the desktop app is restarting.
const WAIT_FOR_APP: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 8_000 });

/// A line in activity.log (unix seconds, tab, what happened), which the Activity page shows.
pub fn log_activity(home: &std::path::Path, text: &str) {
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(home.join("activity.log")) {
        let _ = writeln!(f, "{}\t{text}", now_secs());
    }
}

#[derive(Clone, Debug)]
pub struct AgentInfo {
    pub id: u64,
    pub name: String,
    pub paused: bool,
    pub stopped: bool,
    /// What it is doing, or did last.
    pub task: String,
    busy: bool,
    last: Instant,
    /// Hash of the agent's own token, when it sent one.
    key: Option<String>,
}

impl AgentInfo {
    pub fn working(&self) -> bool {
        !self.paused && !self.stopped && (self.busy || self.last.elapsed() < Duration::from_secs(5))
    }
}

#[derive(Clone, Debug)]
pub struct Step {
    pub n: u64,
    pub at: u64,
    pub agent: String,
    pub text: String,
    /// "waiting" while it runs or is asked about, then "done", "refused" or "failed".
    pub outcome: String,
    pub detail: String,
}

/// What the agent is about to touch, in phone screen pixels.
#[derive(Clone, Debug)]
pub struct Preview {
    pub x: i64,
    pub y: i64,
    /// left, top, right, bottom of the element, when the last screen reading knew it.
    pub rect: Option<[i64; 4]>,
    pub label: String,
    /// End point of a swipe.
    pub to: Option<(i64, i64)>,
    pub until: Instant,
}

#[derive(Clone, Debug)]
pub struct Ask {
    pub id: u64,
    pub agent: String,
    pub title: String,
    pub detail: String,
    pub since: Instant,
}

#[derive(Default, Clone)]
pub struct Note {
    /// Android's own name for it, so an update replaces the old one.
    pub key: String,
    pub app: String,
    pub title: String,
    pub text: String,
    /// The app's logo (PNG in base64, as the phone sent it; may be empty) and when it arrived, in unix seconds.
    pub icon: String,
    pub at: u64,
    /// It can be replied to.
    pub reply: bool,
}

#[derive(Default, Clone)]
pub struct Snapshot {
    pub agents: Vec<AgentInfo>,
    pub steps: Vec<Step>,
    pub preview: Option<Preview>,
    pub asks: Vec<Ask>,
    pub take_over: bool,
    /// What the phone last said about its rules (paused, readonly, rules).
    pub rules: Value,
    pub phone_linked: bool,
    /// Percent, and whether it is charging, as the phone last said.
    pub battery: Option<(u8, bool)>,
    /// The phone's newest notifications, newest first. Kept in memory only, never logged, never shown to agents.
    pub notes: Vec<Note>,
    /// Goes up with every notification, so a window can tell which are new.
    pub note_count: u64,
    /// The phone said Notification access is not allowed yet.
    pub notes_off: bool,
    /// Set while a protected app is in front on the phone: the picture and all input are paused there.
    pub protected: Option<String>,
    /// The phone's real screen size (agent coordinates are in these pixels); 0 until the phone said.
    pub screen: (u16, u16),
    /// A call on the phone: "ringing" or "on", the number, and the contact's name ("" if unknown).
    pub call: Option<(String, String, String)>,
}

#[derive(Default)]
struct St {
    snap: Snapshot,
    /// This computer's screen size, from the last picture an agent took of it.
    screen_here: Option<(u32, u32)>,
    /// Agents already told they are using this computer (one desktop notice each).
    computer_told: std::collections::HashSet<u64>,
    bounds: Vec<(String, [i64; 4])>,
    next_step: u64,
    lost: String,
    phone: String,
}

struct Inner {
    home: PathBuf,
    token: String,
    port: u16,
    st: Mutex<St>,
    link: Mutex<Option<Arc<Link>>>,
    pending: Mutex<HashMap<u64, mpsc::Sender<Value>>>,
    next_cmd: AtomicU64,
    next_agent: AtomicU64,
    /// Why there is no phone, for the answer an agent gets (set by whoever keeps the link up).
    hint: Mutex<String>,
    /// The screen picture being handed to an agent.
    last_png: Mutex<Vec<u8>>,
    /// Clipboard and files for you (never for agents).
    files: crate::transfer::Files,
}

#[derive(Clone)]
pub struct AgentHub(Arc<Inner>);

struct Fail {
    msg: String,
    /// No encrypted link at all (for example a USB-only session): the MCP answers with its fallback phone, which only says why.
    fallback: bool,
}

fn fail(msg: impl Into<String>) -> Fail {
    Fail { msg: msg.into(), fallback: false }
}

/// "claude-code" becomes "Claude Code".
fn pretty(name: &str) -> String {
    let n = name.to_lowercase();
    if n.contains("claude") {
        "Claude Code".into()
    } else if n.contains("codex") {
        "Codex".into()
    } else if name.is_empty() {
        "An agent".into()
    } else {
        name.to_string()
    }
}

impl AgentHub {
    /// Starts the local socket and writes `agent.json`.
    pub fn start(home: PathBuf) -> std::io::Result<AgentHub> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let token = hex(&random::<16>());
        let file = home.join("agent.json");
        fs::write(&file, json!({"port": port, "token": token}).to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&file, fs::Permissions::from_mode(0o600));
        }
        let hub = AgentHub(Arc::new(Inner {
            last_png: Mutex::new(Vec::new()),
            files: crate::transfer::Files::new(&home, crate::transfer::downloads_dir()),
            home,
            token,
            port,
            st: Mutex::new(St::default()),
            link: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            next_cmd: AtomicU64::new(1 << 40), // far from the ids the desktop's own commands use
            next_agent: AtomicU64::new(1),
            hint: Mutex::new(String::new()),
        }));
        let h = hub.clone();
        thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let h = h.clone();
                thread::spawn(move || h.serve(conn));
            }
        });
        Ok(hub)
    }

    /// Clipboard and file transfer for the window. It follows the phone link set by `set_link`.
    pub fn files(&self) -> crate::transfer::Files {
        self.0.files.clone()
    }

    pub fn port(&self) -> u16 {
        self.0.port
    }

    /// Why no phone is linked (see `Hub::link_hint`); agents are told this instead of a guess.
    pub fn set_hint(&self, text: String) {
        *self.0.hint.lock().unwrap() = text;
    }

    fn hint(&self) -> String {
        self.0.hint.lock().unwrap().clone()
    }

    /// The model name of the phone on the encrypted link, or "" when there is none.
    pub fn phone_name(&self) -> String {
        let st = self.0.st.lock().unwrap();
        if st.snap.phone_linked { st.phone.clone() } else { String::new() }
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut s = self.0.st.lock().unwrap().snap.clone();
        if s.preview.as_ref().is_some_and(|p| p.until < Instant::now()) {
            s.preview = None;
        }
        s
    }

    // ---- The phone side ----

    /// A phone link used for agents only, while the picture comes over a USB cable. Returns when the link ends.
    pub fn serve_link(&self, ready: crate::pairing::Ready) {
        let link = ready.link;
        self.set_link(Some(link.clone()), &ready.phone);
        // A phone that vanished (Wi-Fi gone, app killed) says nothing, so we ask it and give up when it stays quiet.
        link.set_recv_timeout(Some(DEAD_AFTER));
        let pinger = link.clone();
        thread::spawn(move || {
            while pinger.send(ty::PING, b"").is_ok() {
                thread::sleep(PING_EVERY);
            }
        });
        loop {
            let (t, body) = match link.recv() {
                Ok(frame) => frame,
                Err(e) => {
                    self.lost(format!("no word from the phone ({e})"));
                    break;
                }
            };
            match t {
                ty::REPLY => self.on_reply(&body),
                ty::EVENT => self.on_event(&body),
                ty::VIDEO_INFO => {
                    if let Ok(v) = serde_json::from_slice::<Value>(&body) {
                        self.set_screen(v["sw"].as_u64().unwrap_or(0) as u16, v["sh"].as_u64().unwrap_or(0) as u16);
                    }
                }
                ty::PING => {
                    let _ = link.send(ty::PONG, &body);
                }
                ty::BYE => {
                    self.lost("the phone said goodbye (disconnected there)".into());
                    break;
                }
                _ => {
                    self.0.files.on_frame(t, &body); // the video is not wanted here, but files and the clipboard are
                }
            }
        }
        self.set_link(None, "");
        link.close();
    }

    pub fn set_screen(&self, w: u16, h: u16) {
        self.0.st.lock().unwrap().snap.screen = (w, h);
    }

    /// Hangs up the phone link, whatever is using it.
    pub fn close_link(&self) {
        if let Some(l) = self.0.link.lock().unwrap().clone() {
            l.close();
        }
    }

    /// The desktop calls this when a phone link goes up (Some) or ends (None).
    pub fn set_link(&self, link: Option<Arc<Link>>, phone: &str) {
        let mut st = self.0.st.lock().unwrap();
        let (was, why) = (st.snap.phone_linked, std::mem::take(&mut st.lost));
        match (was, link.is_some()) {
            (false, true) => log_activity(&self.0.home, &format!("Phone link up ({phone})")),
            (true, false) => log_activity(&self.0.home, &format!("Phone link lost: {}", if why.is_empty() { "closed by Ferry".to_string() } else { why })),
            _ => {}
        }
        st.snap.phone_linked = link.is_some();
        st.phone = phone.to_string();
        if link.is_none() {
            st.snap.protected = None;
            st.snap.asks.clear();
            st.snap.rules = Value::Null;
            st.snap.battery = None;
            st.snap.notes.clear(); // the phone sends what it still has when it is back
            st.snap.call = None;
            st.bounds.clear();
        }
        drop(st);
        self.0.files.set_link(link.clone());
        *self.0.link.lock().unwrap() = link;
    }

    /// Why the link is about to be dropped, for the log.
    pub fn lost(&self, why: String) {
        self.0.st.lock().unwrap().lost = why;
    }

    /// A REPLY frame from the phone.
    pub fn on_reply(&self, body: &[u8]) {
        let Ok(v) = serde_json::from_slice::<Value>(body) else { return };
        if let Some(tx) = v["id"].as_u64().and_then(|id| self.0.pending.lock().unwrap().remove(&id)) {
            let _ = tx.send(v);
        }
    }

    /// An EVENT frame from the phone: an approval it needs, one that is finished, or its rules.
    pub fn on_event(&self, body: &[u8]) {
        let Ok(v) = serde_json::from_slice::<Value>(body) else { return };
        let mut st = self.0.st.lock().unwrap();
        match v["e"].as_str().unwrap_or("") {
            "ask" => {
                let id = v["id"].as_u64().unwrap_or(0);
                let name = v["agent"].as_str().unwrap_or("");
                // The question can arrive just after you pressed Stop: answer no at once.
                if st.snap.take_over || st.snap.agents.iter().any(|a| a.name == name && (a.paused || a.stopped)) {
                    drop(st);
                    return self.answer(id, false);
                }
                st.snap.asks.retain(|a| a.id != id);
                st.snap.asks.push(Ask { id, agent: v["agent"].as_str().unwrap_or("").into(), title: v["title"].as_str().unwrap_or("").into(), detail: v["detail"].as_str().unwrap_or("").into(), since: Instant::now() });
            }
            "ask_done" => {
                let id = v["id"].as_u64().unwrap_or(0);
                // Answered on the phone (or timed out): the computer never saw the answer, so write it down here.
                if let Some(a) = st.snap.asks.iter().find(|a| a.id == id).cloned() {
                    let said = if v["allow"].as_bool() == Some(true) { "approved" } else { "denied (or no answer)" };
                    drop(st);
                    crate::mcp::log(&self.0.home, &format!("You {said} on the phone: {} ({})", a.title, a.agent));
                    st = self.0.st.lock().unwrap();
                }
                st.snap.asks.retain(|a| a.id != id);
            }
            "rules" => st.snap.rules = v,
            "battery" => {
                st.snap.battery = v["level"].as_u64().map(|l| (l.min(100) as u8, v["charging"] == true));
                st.snap.notes_off = v["notes"] == false;
            }
            "note" => {
                let field = |k: &str| v[k].as_str().unwrap_or("").to_string();
                let note = Note { key: field("key"), app: field("app"), title: field("title"), text: field("text"), icon: field("icon"), at: v["at"].as_u64().unwrap_or(0), reply: v["reply"] == true };
                let same = st.snap.notes.iter().any(|n| n.key == note.key && n.title == note.title && n.text == note.text);
                st.snap.notes.retain(|n| n.key != note.key);
                st.snap.notes.insert(0, note);
                st.snap.notes.truncate(20);
                // What was already in the phone's shade, or says nothing new, does not pop up again.
                if !same && v["quiet"] != true {
                    st.snap.note_count += 1;
                }
            }
            "call" => {
                let field = |k: &str| v[k].as_str().unwrap_or("").to_string();
                st.snap.call = (field("state") != "idle").then(|| (field("state"), field("number"), field("name")));
            }
            "note_gone" => st.snap.notes.retain(|n| v["key"].as_str() != Some(n.key.as_str())),
            "protected" => st.snap.protected = (v["on"] != false).then(|| v["app"].as_str().unwrap_or("a protected app").to_string()),
            _ => {}
        }
    }

    /// You answered an approval on the computer. The phone also lets you answer there; the first answer wins.
    pub fn answer(&self, id: u64, allow: bool) {
        // An agent using this computer could click Allow on its own question in this window: a Yes just after an agent's
        // click or key counts as nothing. You answer again, or on the phone.
        if allow && self.computer_busy() {
            return;
        }
        self.0.st.lock().unwrap().snap.asks.retain(|a| a.id != id);
        if let Some(l) = self.0.link.lock().unwrap().clone() {
            let _ = l.send(ty::ANSWER, json!({"id": id, "allow": allow}).to_string().as_bytes());
        }
    }

    /// True for 2 seconds after an agent clicked or typed on this computer. Ferry's own approval and settings buttons
    /// ignore clicks then, so an agent cannot approve itself or loosen its own rules through this window.
    pub fn computer_busy(&self) -> bool {
        crate::computer::busy()
    }

    /// One computer tool call: the switch, Pause all and Stop, then the action, with a step in the activity list.
    fn computer(&self, agent: u64, info: &AgentInfo, tool: &str, args: &Value, readonly: bool) -> Result<Value, Fail> {
        use crate::computer as pc;
        if !self.0.home.join(COMPUTER_ON).exists() {
            return Err(fail("Blocked: \"Let agents use this computer\" is off in Ferry (Agents tab). Ask the user to turn it on."));
        }
        if info.stopped {
            return Err(fail("You stopped this agent in Ferry. Ask the user before trying again."));
        }
        if info.paused {
            return Err(fail("The user paused this agent in Ferry. Wait, or ask the user."));
        }
        let looking = tool == "computer_screenshot";
        if !looking && readonly {
            return Err(fail("Read-only mode: agents may look but not touch."));
        }
        let at = |k: &str| args[k].as_i64().or_else(|| args[k].as_f64().map(|f| f as i64)).map(|v| v as i32).ok_or_else(|| fail(format!("missing or invalid '{k}' (integer)")));
        let text = match tool {
            "computer_screenshot" => "Looked at this computer's screen".to_string(),
            "computer_click" => format!("Clicked at {}, {} on this computer", at("x")?, at("y")?),
            "computer_move" => format!("Pointed at {}, {} on this computer", at("x")?, at("y")?),
            "computer_scroll" => "Scrolled on this computer".to_string(),
            "computer_type" => format!("Typed “{}” on this computer", args["text"].as_str().unwrap_or("").chars().take(40).collect::<String>()),
            "computer_key" => format!("Pressed {} on this computer", args["key"].as_str().unwrap_or("")),
            _ => return Err(fail("unknown tool")),
        };
        if !looking && self.0.st.lock().unwrap().computer_told.insert(agent) {
            let _ = std::process::Command::new("notify-send").args(["-a", "Ferry", "--", &format!("{} is using this computer", info.name), "Pause all agents in Ferry stops it."]).spawn();
        }
        let step = self.begin(agent, &info.name, &text);
        let size = match self.0.st.lock().unwrap().screen_here {
            Some(s) if !looking => Ok(s),
            _ => pc::screenshot(&self.0.home).map(|png| (pc::png_size(&png).unwrap_or((1920, 1080)), png)).map(|(s, png)| {
                self.0.st.lock().unwrap().screen_here = Some(s);
                if looking {
                    *self.0.last_png.lock().unwrap() = png;
                }
                s
            }),
        };
        let done = size.and_then(|size| {
            if !looking {
                pc::mark_agent_input(); // before the input lands, so the Ferry window ignores it as yours
            }
            let r = match tool {
                "computer_screenshot" => return Ok(json!({"image": base64::engine::general_purpose::STANDARD.encode(std::mem::take(&mut *self.0.last_png.lock().unwrap())), "mime": "image/png", "text": format!("This computer's screen, {} x {} pixels. Clicks use these pixels.", size.0, size.1)})),
                "computer_click" => pc::click(size, at("x").map_err(|f| f.msg)?, at("y").map_err(|f| f.msg)?, args["button"].as_str().unwrap_or("left"), args["double"] == true),
                "computer_move" => pc::point(size, at("x").map_err(|f| f.msg)?, at("y").map_err(|f| f.msg)?),
                "computer_scroll" => pc::scroll(size, at("x").map_err(|f| f.msg)?, at("y").map_err(|f| f.msg)?, args["down"].as_i64().unwrap_or(0) as i32, args["right"].as_i64().unwrap_or(0) as i32),
                "computer_type" => pc::type_text(size, args["text"].as_str().ok_or("missing 'text'")?),
                _ => pc::key(size, args["key"].as_str().ok_or("missing 'key'")?),
            };
            if !looking {
                pc::mark_agent_input();
            }
            r.map(|_| json!({"text": "done"}))
        });
        match done {
            Ok(v) => {
                self.finish(agent, step, "done", "");
                Ok(v)
            }
            Err(e) => {
                self.finish(agent, step, "failed", &e);
                Err(fail(e))
            }
        }
    }

    /// Changes a rule on the phone as the person (the phone applies it, and reports back). Keys: paused, readonly, rule_read ...
    pub fn set_phone_rule(&self, key: &str, value: Value) {
        let tightening = matches!(key, "paused" | "readonly") && value == json!(true);
        if self.computer_busy() && !tightening {
            return;
        }
        if let Some(l) = self.0.link.lock().unwrap().clone() {
            let id = self.0.next_cmd.fetch_add(1, Ordering::Relaxed);
            let _ = l.send(ty::CMD, json!({"id": id, "who": "you", "op": "set", "key": key, "value": value}).to_string().as_bytes());
        }
    }

    /// Asks the phone for something as you (not an agent). The answer arrives on the receiver; a dead link closes it.
    pub fn ask_phone(&self, mut op: Value) -> mpsc::Receiver<Value> {
        let (tx, rx) = mpsc::channel();
        if self.computer_busy() {
            let _ = tx.send(json!({"ok": false, "error": "Ignored: an agent was using this computer just then. Click again."}));
            return rx;
        }
        if let Some(l) = self.0.link.lock().unwrap().clone() {
            let id = self.0.next_cmd.fetch_add(1, Ordering::Relaxed);
            op["id"] = json!(id);
            op["who"] = json!("you");
            self.0.pending.lock().unwrap().insert(id, tx);
            if l.send(ty::CMD, op.to_string().as_bytes()).is_err() {
                self.0.pending.lock().unwrap().remove(&id);
            }
        }
        rx
    }

    /// You left the screen view: the phone stops taking pictures.
    pub fn unwatch(&self) {
        if let Some(l) = self.0.link.lock().unwrap().clone() {
            let id = self.0.next_cmd.fetch_add(1, Ordering::Relaxed);
            let _ = l.send(ty::CMD, json!({"id": id, "who": "you", "op": "watch", "on": false}).to_string().as_bytes());
        }
    }

    /// You opening the phone's screen from the computer: wake it and ask for the view that needs no tap on the phone.
    pub fn watch(&self) {
        if let Some(l) = self.0.link.lock().unwrap().clone() {
            for mut op in [json!({"op": "key", "key": "WAKE"}), json!({"op": "watch"})] {
                op["id"] = json!(self.0.next_cmd.fetch_add(1, Ordering::Relaxed));
                op["who"] = json!("you");
                let _ = l.send(ty::CMD, op.to_string().as_bytes());
            }
        }
    }

    // ---- Controls for the Agent tab ----

    pub fn pause(&self, id: u64, on: bool) {
        self.with_agent(id, |a| a.paused = on);
        if on {
            self.cancel_queued(self.agent(id).map(|a| a.name)); // before denying: a "no" frees the phone to run the next one
            self.deny_waiting(self.agent(id).map(|a| a.name));
        }
    }

    /// Stop: no more actions from this agent, and the one in flight is given up. Resume brings it back.
    pub fn stop(&self, id: u64) {
        self.with_agent(id, |a| {
            a.stopped = true;
            a.busy = false;
        });
        self.cancel_queued(self.agent(id).map(|a| a.name));
        self.deny_waiting(self.agent(id).map(|a| a.name));
    }

    pub fn resume(&self, id: u64) {
        if self.computer_busy() {
            return;
        }
        self.with_agent(id, |a| {
            a.stopped = false;
            a.paused = false;
        });
    }

    /// Take over: agents wait while you use the phone yourself.
    pub fn take_over(&self, on: bool) {
        if !on && self.computer_busy() {
            return;
        }
        self.0.st.lock().unwrap().snap.take_over = on;
        if on {
            self.cancel_queued(Some(String::new()));
            let asking: Vec<u64> = self.0.st.lock().unwrap().snap.asks.iter().map(|a| a.id).collect();
            asking.into_iter().for_each(|id| self.answer(id, false));
        }
    }

    /// Tells the phone to drop this agent's commands that are still waiting their turn ("" means every agent). A command that
    /// is already running finishes. An older phone app answers "unknown command" and nothing else happens.
    fn cancel_queued(&self, agent: Option<String>) {
        let (Some(name), Some(link)) = (agent, self.0.link.lock().unwrap().clone()) else { return };
        let id = self.0.next_cmd.fetch_add(1, Ordering::Relaxed); // everything with a lower number was sent before this
        let _ = link.send(ty::CMD, json!({"id": id, "who": "you", "op": "cancel", "agent": name}).to_string().as_bytes());
    }

    /// Answers "no" to every approval this agent has waiting on the phone, so a later tap on Allow cannot run it.
    /// Two agents with the same name are not told apart by the phone, so both are denied.
    fn deny_waiting(&self, agent: Option<String>) {
        let Some(name) = agent else { return };
        let asking: Vec<u64> = self.0.st.lock().unwrap().snap.asks.iter().filter(|a| a.agent == name).map(|a| a.id).collect();
        asking.into_iter().for_each(|id| self.answer(id, false));
    }

    /// Pause all agents: the STOP file (for the adb path and this hub) and the phone's own switch.
    pub fn pause_all(&self, on: bool) {
        if !on && self.computer_busy() {
            return;
        }
        let file = self.0.home.join("STOP");
        if on {
            let _ = fs::write(file, "");
        } else {
            let _ = fs::remove_file(file);
        }
        self.set_phone_rule("paused", json!(on));
    }

    fn with_agent(&self, id: u64, f: impl FnOnce(&mut AgentInfo)) {
        if let Some(a) = self.0.st.lock().unwrap().snap.agents.iter_mut().find(|a| a.id == id) {
            f(a);
        }
    }

    // ---- The local socket ----

    fn serve(&self, conn: TcpStream) {
        let Ok(mut out) = conn.try_clone() else { return };
        let mut lines = BufReader::new(conn).lines();
        let Some(Ok(first)) = lines.next() else { return };
        let hello: Value = serde_json::from_str(&first).unwrap_or(Value::Null);
        if hello["t"] != "hello" || hello["token"].as_str() != Some(self.0.token.as_str()) {
            let _ = writeln!(out, "{}", json!({"t": "error", "error": "bad token"}));
            return;
        }
        let id = self.0.next_agent.fetch_add(1, Ordering::Relaxed);
        let key = hello["agent_token"].as_str().filter(|t| !t.is_empty()).map(registry::hash);
        let name = self.name_for(key.as_deref(), hello["name"].as_str().unwrap_or(""));
        self.0.st.lock().unwrap().snap.agents.push(AgentInfo { id, name, paused: false, stopped: false, task: "Connected".into(), busy: false, last: Instant::now() - Duration::from_secs(60), key });
        let _ = writeln!(out, "{}", json!({"t": "ok"}));
        for line in lines.map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v["t"] != "call" {
                continue;
            }
            let reply = match self.call(id, v["tool"].as_str().unwrap_or(""), &v["args"]) {
                Ok(mut r) => {
                    r["t"] = json!("res");
                    r["id"] = v["id"].clone();
                    r["ok"] = json!(true);
                    r
                }
                Err(f) => json!({"t": "res", "id": v["id"], "ok": false, "error": f.msg, "fallback": f.fallback}),
            };
            if writeln!(out, "{reply}").is_err() {
                break;
            }
        }
        // An agent that is gone must not leave the phone tapping.
        let name = self.agent(id).map(|a| a.name);
        self.cancel_queued(name);
        self.0.st.lock().unwrap().snap.agents.retain(|a| a.id != id);
    }

    fn agent(&self, id: u64) -> Option<AgentInfo> {
        self.0.st.lock().unwrap().snap.agents.iter().find(|a| a.id == id).cloned()
    }

    /// A registered agent goes by its registered name, whatever it calls itself. Anyone else borrowing such a name is marked.
    fn name_for(&self, key: Option<&str>, claimed: &str) -> String {
        let registered = registry::list(&self.0.home).unwrap_or_default();
        if let Some(e) = registered.iter().find(|e| Some(e.hash.as_str()) == key) {
            return e.name.clone();
        }
        let name = pretty(claimed);
        if registered.iter().any(|e| e.name.eq_ignore_ascii_case(&name) || e.name.eq_ignore_ascii_case(claimed)) {
            format!("{name} (unregistered)")
        } else {
            name
        }
    }

    /// May this agent use this tool? Read on every call, so removing an agent takes effect at once.
    fn authorize(&self, agent: &AgentInfo, tool: &str) -> Result<(), String> {
        let registered = registry::list(&self.0.home)?;
        let Some(key) = &agent.key else {
            return if registry::required(&self.0.home) { Err("Blocked: only registered agents may use this phone. Ask the user to run `ferry agent add`.".into()) } else { Ok(()) };
        };
        let entry = registered.iter().find(|e| &e.hash == key).ok_or("Blocked: this agent's token is not registered, or the user removed it.")?;
        match registry::scope_for(tool) {
            Some(scope) if !entry.scopes.iter().any(|s| s == scope) => Err(format!("Blocked: {} does not have the {scope} permission.", entry.name)),
            _ => Ok(()),
        }
    }

    /// One tool call from an agent.
    fn call(&self, agent: u64, tool: &str, args: &Value) -> Result<Value, Fail> {
        let info = self.agent(agent).ok_or_else(|| fail("unknown agent"))?;
        let quiet = tool == "phone_foreground"; // the MCP's own guard check, not something the agent chose to do
        if let Err(why) = self.authorize(&info, tool) {
            crate::mcp::log(&self.0.home, &format!("{} {tool} [refused: {why}]", info.name));
            return Err(fail(why));
        }
        if tool == "phone_devices" || tool == "phone_connect" {
            let st = self.0.st.lock().unwrap();
            let mut text = if st.snap.phone_linked { format!("{} (encrypted Ferry link, through the Ferry desktop app)", st.phone) } else { format!("No phone is linked. {}", self.hint()) };
            if let Some(app) = &st.snap.protected {
                text = format!("{text}\nprotected_application_active: {app} is in front. Wait until the user leaves it; HOME also leaves.");
            }
            return Ok(json!({"text": text}));
        }
        let settings = crate::guard::Settings::load(false, "", self.0.home.clone());
        if settings.stopped() {
            return Err(fail("Kill switch is on: Pause all agents is active in Ferry."));
        }
        if tool.starts_with("computer_") {
            return self.computer(agent, &info, tool, args, settings.readonly);
        }
        let (op, text, point, to) = plan(tool, args).map_err(fail)?;
        let looks = ["ui", "wait", "screenshot", "foreground", "repeat_stop", "idle", "sms_threads", "sms_thread", "calls"].iter().any(|o| op["op"] == *o); // stopping is always safe
        if !looks && settings.readonly {
            return Err(fail("Read-only mode: agents may look but not touch."));
        }
        if info.stopped {
            return Err(fail("You stopped this agent in Ferry. Ask the user before trying again."));
        }
        if info.paused {
            return Err(fail("The user paused this agent in Ferry. Wait, or ask the user."));
        }
        if self.0.st.lock().unwrap().snap.take_over {
            return Err(fail("The user took over the phone. Wait until they hand it back."));
        }
        let since = Instant::now();
        let link = loop {
            if let Some(l) = self.0.link.lock().unwrap().clone() {
                break l;
            }
            if since.elapsed() >= WAIT_FOR_LINK || self.agent(agent).is_none_or(|a| a.stopped) {
                return Err(Fail { msg: format!("{} It keeps trying by itself; try again shortly.", self.hint()), fallback: true });
            }
            thread::sleep(Duration::from_millis(100));
        };
        // Show what is about to be touched, then give a moment to see it (and to press Pause or Stop) before it happens.
        let step = if quiet { 0 } else { self.begin(agent, &info.name, &text) };
        if let Some((x, y)) = point {
            let (label, rect) = self.element_at(x, y);
            self.0.st.lock().unwrap().snap.preview = Some(Preview { x, y, rect, label, to, until: Instant::now() + OUTLINE + Duration::from_millis(500) });
            let start = Instant::now();
            // The owner may trade this moment for speed. The outline still shows.
            let wait = if self.0.home.join("NO_TAP_WAIT").exists() { Duration::ZERO } else { OUTLINE };
            while start.elapsed() < wait {
                thread::sleep(Duration::from_millis(40));
                let held = self.agent(agent).is_none_or(|a| a.paused || a.stopped) || self.0.st.lock().unwrap().snap.take_over;
                if held {
                    self.0.st.lock().unwrap().snap.preview = None;
                    self.finish(agent, step, "refused", "Held back before it ran");
                    return Err(fail("Held back by the user in Ferry before the action ran."));
                }
            }
        }
        let result = self.send_and_wait(&link, agent, op);
        let reply = match result {
            Ok(r) if r["ok"] == true => {
                self.finish(agent, step, "done", "");
                r
            }
            Ok(r) => {
                let why = r["error"].as_str().unwrap_or("the phone said no").to_string();
                let refused = ["denied", "Blocked", "Kill switch", "Read-only", "rule", "blocked"].iter().any(|w| why.contains(w));
                self.finish(agent, step, if refused { "refused" } else { "failed" }, &why);
                return Err(fail(why));
            }
            Err(e) => {
                self.finish(agent, step, "failed", &e.msg);
                return Err(e);
            }
        };
        // Most answers are text; lists of texts and calls come as JSON, which agents read well as it is.
        let out = reply["result"].as_str().map_or_else(|| reply["result"].to_string(), str::to_string);
        Ok(match tool {
            "phone_screenshot" => json!({"image": out}),
            "phone_ui" | "phone_wait" => json!({"text": self.keep_bounds(&out)}),
            _ => json!({"text": out}),
        })
    }

    fn send_and_wait(&self, link: &Link, agent: u64, mut op: Value) -> Result<Value, Fail> {
        let id = self.0.next_cmd.fetch_add(1, Ordering::Relaxed);
        op["id"] = json!(id);
        op["agent"] = json!(self.agent(agent).map(|a| a.name).unwrap_or_default()); // no "who":"you": the phone treats this as an agent
        let (tx, rx) = mpsc::channel();
        self.0.pending.lock().unwrap().insert(id, tx);
        if link.send(ty::CMD, op.to_string().as_bytes()).is_err() {
            self.0.pending.lock().unwrap().remove(&id);
            return Err(Fail { msg: "The link to the phone dropped.".into(), fallback: true });
        }
        let deadline = Instant::now() + Duration::from_secs(60); // an approval on the phone can take 30 s
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(v) => return Ok(v),
                Err(_) => {
                    if self.agent(agent).is_none_or(|a| a.stopped) {
                        self.0.pending.lock().unwrap().remove(&id);
                        return Err(fail("Stopped by the user in Ferry."));
                    }
                    if Instant::now() > deadline {
                        self.0.pending.lock().unwrap().remove(&id);
                        return Err(fail("The phone did not answer in time."));
                    }
                }
            }
        }
    }

    fn begin(&self, agent: u64, name: &str, text: &str) -> u64 {
        let mut st = self.0.st.lock().unwrap();
        st.next_step += 1;
        let n = st.next_step;
        st.snap.steps.push(Step { n, at: now_secs(), agent: name.into(), text: text.into(), outcome: "waiting".into(), detail: String::new() });
        let extra = st.snap.steps.len().saturating_sub(200);
        st.snap.steps.drain(..extra);
        if let Some(a) = st.snap.agents.iter_mut().find(|a| a.id == agent) {
            a.task = text.into();
            a.busy = true;
        }
        n
    }

    fn finish(&self, agent: u64, step: u64, outcome: &str, detail: &str) {
        if step == 0 {
            return;
        }
        let mut st = self.0.st.lock().unwrap();
        let mut line = None;
        if let Some(s) = st.snap.steps.iter_mut().find(|s| s.n == step) {
            s.outcome = outcome.into();
            s.detail = detail.into();
            line = Some(format!("{} {}{}", s.agent, s.text, if outcome == "done" { String::new() } else { format!(" [{outcome}: {detail}]") }));
        }
        if let Some(a) = st.snap.agents.iter_mut().find(|a| a.id == agent) {
            a.busy = false;
            a.last = Instant::now();
        }
        drop(st);
        if let Some(l) = line.filter(|_| outcome != "done") {
            crate::mcp::log(&self.0.home, &l); // every call is already in the log by the MCP server; this adds what was refused or failed
        }
    }

    /// Remembers where each element is, and returns the text without the position data the phone adds.
    fn keep_bounds(&self, ui: &str) -> String {
        let mut bounds = vec![];
        let clean: Vec<&str> = ui
            .lines()
            .map(|l| match l.rsplit_once(" #") {
                Some((rest, b)) => {
                    let n: Vec<i64> = b.split(',').filter_map(|v| v.trim().parse().ok()).collect();
                    if n.len() == 4 {
                        let label = rest.rsplit_once(" @ ").map_or(rest, |(t, _)| t).trim_end_matches(" [clickable]");
                        bounds.push((label.to_string(), [n[0], n[1], n[2], n[3]]));
                    }
                    rest
                }
                None => l,
            })
            .collect();
        self.0.st.lock().unwrap().bounds = bounds;
        clean.join("\n")
    }

    /// The smallest element from the last screen reading that holds the point.
    fn element_at(&self, x: i64, y: i64) -> (String, Option<[i64; 4]>) {
        let st = self.0.st.lock().unwrap();
        st.bounds
            .iter()
            .filter(|(_, r)| r[0] <= x && x <= r[2] && r[1] <= y && y <= r[3])
            .min_by_key(|(_, r)| (r[2] - r[0]) * (r[3] - r[1]))
            .map_or((String::new(), None), |(l, r)| (l.clone(), Some(*r)))
    }
}

type Plan = (Value, String, Option<(i64, i64)>, Option<(i64, i64)>);

/// Agents text and call plain numbers only: digits and a leading +, never codes like **21* (the phone checks this too).
fn plain_number(n: &str) -> Result<&str, String> {
    let digits = n.strip_prefix('+').unwrap_or(n);
    if digits.is_empty() || digits.len() > 19 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return Err("number must be digits with an optional leading +, like +15550100 (no spaces, * or #)".into());
    }
    Ok(n)
}

/// The phone command for a tool, how to describe it, and the point it touches (to outline it first).
fn plan(tool: &str, a: &Value) -> Result<Plan, String> {
    Ok(match tool {
        "phone_screenshot" => (json!({"op": "screenshot"}), "Took a screenshot".into(), None, None),
        "phone_ui" => (json!({"op": "ui", "bounds": true}), "Read the screen".into(), None, None),
        "phone_foreground" => (json!({"op": "foreground"}), "Checked the app on screen".into(), None, None),
        "phone_repeat_tap" => {
            let (x, y) = (int(a, "x")?, int(a, "y")?);
            let (min, max, length) = (int(a, "min_gap_ms")?, int(a, "max_gap_ms")?, int(a, "max_ms")?);
            (json!({"op": "repeat", "x": x, "y": y, "min_gap_ms": min, "max_gap_ms": max, "max_ms": length}), format!("Repeat tapping at {x}, {y}"), Some((x, y)), None)
        }
        "phone_repeat_stop" => (json!({"op": "repeat_stop"}), "Stopped repeat tapping".into(), None, None),
        "phone_idle" => (json!({"op": "idle"}), "Checked when you last touched the phone".into(), None, None),
        "phone_wait" => (json!({"op": "wait", "text": a["text"].as_str().unwrap_or(""), "timeout_ms": a["timeout_ms"].as_u64().unwrap_or(5000)}), "Watched the screen".into(), None, None),
        "phone_tap" => {
            let (x, y) = (int(a, "x")?, int(a, "y")?);
            (json!({"op": "tap", "x": x, "y": y}), format!("Tapped at {x}, {y}"), Some((x, y)), None)
        }
        "phone_swipe" => {
            let (x1, y1, x2, y2) = (int(a, "x1")?, int(a, "y1")?, int(a, "x2")?, int(a, "y2")?);
            (json!({"op": "swipe", "x1": x1, "y1": y1, "x2": x2, "y2": y2, "ms": a["ms"].as_i64().unwrap_or(300)}), "Swiped".into(), Some((x1, y1)), Some((x2, y2)))
        }
        // A long press is a swipe that goes nowhere, so an older phone app can do it too.
        "phone_long_press" => {
            let (x, y) = (int(a, "x")?, int(a, "y")?);
            let ms = a["ms"].as_i64().unwrap_or(800);
            (json!({"op": "swipe", "x1": x, "y1": y, "x2": x, "y2": y, "ms": ms}), format!("Long-pressed at {x}, {y}"), Some((x, y)), None)
        }
        "phone_drag" => {
            let (x1, y1, x2, y2) = (int(a, "x1")?, int(a, "y1")?, int(a, "x2")?, int(a, "y2")?);
            (json!({"op": "drag", "x1": x1, "y1": y1, "x2": x2, "y2": y2, "ms": a["ms"].as_i64().unwrap_or(500)}), "Dragged".into(), Some((x1, y1)), Some((x2, y2)))
        }
        "phone_type" => {
            let t = string(a, "text")?;
            (json!({"op": "type", "text": t}), format!("Typed “{}”", t.chars().take(40).collect::<String>()), None, None)
        }
        "phone_key" => {
            let k = string(a, "key")?;
            (json!({"op": "key", "key": k}), format!("Pressed {k}"), None, None)
        }
        "phone_messages" => match a["number"].as_str().filter(|n| !n.is_empty()) {
            Some(n) => (json!({"op": "sms_thread", "address": n}), format!("Read texts with {n}"), None, None),
            None => (json!({"op": "sms_threads"}), "Read the list of texts".into(), None, None),
        },
        "phone_send_message" => {
            let (n, t) = (plain_number(string(a, "number")?)?, string(a, "text")?);
            (json!({"op": "sms_send", "address": n, "text": t}), format!("Texted {n}: “{}”", t.chars().take(40).collect::<String>()), None, None)
        }
        "phone_calls" => (json!({"op": "calls"}), "Read the call history".into(), None, None),
        "phone_call" => {
            let n = plain_number(string(a, "number")?)?;
            (json!({"op": "call_dial", "address": n}), format!("Called {n}"), None, None)
        }
        "phone_answer_call" => (json!({"op": "call_answer"}), "Answered the call".into(), None, None),
        "phone_hang_up" => (json!({"op": "call_end"}), "Hung up".into(), None, None),
        "phone_open_app" => {
            let p = string(a, "package")?;
            (json!({"op": "open", "package": p}), format!("Opened {p}"), None, None)
        }
        _ => return Err("unknown tool".into()),
    })
}

// ---------------------------------------------------------------------------------------------------------------------
// The MCP side

static CLIENT: Mutex<String> = Mutex::new(String::new());

/// The MCP `initialize` message names the agent (clientInfo.name). The hub shows it.
pub fn set_client_name(name: &str) {
    *CLIENT.lock().unwrap() = name.to_string();
}

struct Conn {
    out: TcpStream,
    lines: BufReader<TcpStream>,
}

/// The other end hung up (nothing is waiting to be read between calls, so a readable end means closed).
fn closed(s: &TcpStream) -> bool {
    if s.set_nonblocking(true).is_err() {
        return true;
    }
    let gone = match s.peek(&mut [0u8; 1]) {
        Ok(n) => n == 0,
        Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
    };
    s.set_nonblocking(false).is_err() || gone
}

// ---- The link without a window ----
// `ferry daemon` keeps the encrypted link to the phone for agents, so no desktop window has to be open. The MCP starts it
// by itself when nothing answers. The desktop app, when you open it, stops it and takes over.

/// A file with this name in the Ferry folder means the person pressed Disconnect: nothing connects to the phone until Connect.
pub const DISCONNECTED: &str = "DISCONNECTED";
/// A file with this name in the Ferry folder lets agents use this computer (the switch in the Agents tab).
pub const COMPUTER_ON: &str = "AGENTS_USE_COMPUTER";
pub const DISCONNECTED_HINT: &str = "The person disconnected Ferry on the computer (the Connect button in the Ferry window). Ask them to press Connect.";

/// Only one daemon at a time: whoever holds this local port is it.
const DAEMON_PORT: u16 = 47213;

fn daemon_allowed() -> bool {
    !cfg!(test) && crate::guard::env_var("FERRY_NO_DAEMON").is_none()
}

/// True when something (the desktop app or a daemon) answers on the port in agent.json.
fn hub_alive(home: &std::path::Path) -> bool {
    let Some(port) = fs::read_to_string(home.join("agent.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["port"].as_u64()) else { return false };
    TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port as u16)), Duration::from_millis(800)).is_ok()
}

#[cfg(unix)]
fn spawn_daemon(home: &std::path::Path) {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let Ok(exe) = std::env::current_exe() else { return };
    let log = fs::OpenOptions::new().create(true).append(true).open(home.join("daemon.log"));
    let mut cmd = Command::new(exe);
    cmd.arg("daemon").stdin(Stdio::null()).stdout(Stdio::null()).stderr(log.map_or_else(|_| Stdio::null(), Stdio::from)).process_group(0); // its own group: it outlives the agent that started it
    let _ = cmd.spawn();
}

#[cfg(windows)]
fn spawn_daemon(home: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    let Ok(exe) = std::env::current_exe() else { return };
    let log = fs::OpenOptions::new().create(true).append(true).open(home.join("daemon.log"));
    // DETACHED_PROCESS | CREATE_NO_WINDOW: it outlives the agent that started it, with no console window
    let mut cmd = Command::new(exe);
    cmd.arg("daemon").stdin(Stdio::null()).stdout(Stdio::null()).stderr(log.map_or_else(|_| Stdio::null(), Stdio::from)).creation_flags(0x0800_0008);
    let _ = cmd.spawn();
}

#[cfg(not(any(unix, windows)))]
fn spawn_daemon(_home: &std::path::Path) {}

/// The headless link. Runs until killed.
pub fn run_daemon(home: PathBuf) {
    if hub_alive(&home) {
        return; // the desktop app, or another daemon, already has it
    }
    let Ok(_only_one) = TcpListener::bind(("127.0.0.1", DAEMON_PORT)) else { return };
    let _ = fs::write(home.join("daemon.pid"), std::process::id().to_string());
    let hub = match crate::pairing::Hub::start(home.clone(), crate::pairing::computer_name()) {
        Ok(h) => h,
        Err(e) => return eprintln!("ferry daemon: could not listen for phones: {e}"),
    };
    hub.start_anywhere();
    let agents = match AgentHub::start(home.clone()) {
        Ok(a) => a,
        Err(e) => return eprintln!("ferry daemon: no local port for agents: {e}"),
    };
    log_activity(&home, "Ferry started (no window)");
    loop {
        if home.join(DISCONNECTED).exists() {
            if let Some(ready) = hub.take_ready() {
                ready.link.close();
            }
            agents.close_link();
            agents.set_hint(DISCONNECTED_HINT.into());
        } else if !agents.snapshot().phone_linked {
            agents.set_hint(hub.link_hint());
            hub.try_known();
            if let Some(ready) = hub.take_ready() {
                let a = agents.clone();
                thread::spawn(move || a.serve_link(ready));
            }
        }
        thread::sleep(Duration::from_secs(2));
    }
}

/// The desktop app calls this when it starts: a daemon steps aside, so only one thing holds the phone.
pub fn stop_daemon(home: &std::path::Path) {
    let file = home.join("daemon.pid");
    let Some(pid) = fs::read_to_string(&file).ok().and_then(|t| t.trim().parse::<u32>().ok()) else { return };
    #[cfg(windows)]
    let is_daemon = std::process::Command::new("tasklist").args(["/NH", "/FI", &format!("PID eq {pid}")]).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("ferry.exe"));
    #[cfg(not(windows))]
    let is_daemon = fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains("daemon"));
    if is_daemon {
        let _ = if cfg!(windows) { std::process::Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).status() } else { std::process::Command::new("kill").arg(pid.to_string()).status() };
        for _ in 0..40 {
            if TcpListener::bind(("127.0.0.1", DAEMON_PORT)).is_ok() {
                break; // the port is free: it is gone
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = fs::remove_file(file);
}

/// A phone that goes through the desktop app's hub, and falls back to another phone when no hub is running.
pub struct Remote {
    home: PathBuf,
    conn: Mutex<Option<Conn>>,
    next: AtomicU64,
    fallback: Box<dyn Phone>,
    /// This agent's own token, from FERRY_AGENT_TOKEN.
    token: Option<String>,
    /// When this process last started the headless link, so it does not do it again and again.
    started: Mutex<Option<Instant>>,
}

impl Remote {
    pub fn new(home: PathBuf, fallback: Box<dyn Phone>) -> Remote {
        Remote { home, conn: Mutex::new(None), next: AtomicU64::new(1), fallback, token: crate::guard::env_var("FERRY_AGENT_TOKEN"), started: Mutex::new(None) }
    }

    pub fn with_token(mut self, token: &str) -> Remote {
        self.token = Some(token.to_string());
        self
    }

    fn connect(&self) -> Option<Conn> {
        let info: Value = serde_json::from_str(&fs::read_to_string(self.home.join("agent.json")).ok()?).ok()?;
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], info["port"].as_u64()? as u16));
        let s = TcpStream::connect_timeout(&addr, Duration::from_millis(400)).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(90))).ok()?;
        let mut c = Conn { out: s.try_clone().ok()?, lines: BufReader::new(s) };
        let hello = json!({"t": "hello", "token": info["token"], "name": CLIENT.lock().unwrap().clone(), "agent_token": self.token});
        writeln!(c.out, "{hello}").ok()?;
        let mut line = String::new();
        c.lines.read_line(&mut line).ok()?;
        (serde_json::from_str::<Value>(&line).ok()?["t"] == "ok").then_some(c)
    }

    /// None: no hub (or no link in it), use the fallback. Some: the hub's answer, refusals included.
    fn go(&self, tool: &str, args: Value) -> Option<Result<Value, String>> {
        let mut guard = self.conn.lock().unwrap();
        // A connection left over from before the app restarted reads as closed: drop it rather than send into it.
        if guard.as_ref().is_some_and(|c| closed(c.lines.get_ref())) {
            *guard = None;
        }
        let since = Instant::now();
        while guard.is_none() {
            *guard = self.connect();
            if guard.is_none() {
                // Nobody is keeping the link: start Ferry's own link without a window, once in a while.
                let mut started = self.started.lock().unwrap();
                if started.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) && daemon_allowed() {
                    *started = Some(Instant::now());
                    spawn_daemon(&self.home);
                }
                drop(started);
                // With no daemon to wait for, no agent.json means no app at all: do not make the caller wait.
                let nobody = !daemon_allowed() && !self.home.join("agent.json").exists();
                if nobody || since.elapsed() >= WAIT_FOR_APP {
                    break;
                }
                thread::sleep(Duration::from_millis(250));
            }
        }
        let c = guard.as_mut()?;
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        if writeln!(c.out, "{}", json!({"t": "call", "id": id, "tool": tool, "args": args})).is_err() {
            *guard = None;
            return None; // nothing was sent
        }
        let mut line = String::new();
        if !matches!(c.lines.read_line(&mut line), Ok(n) if n > 0) {
            *guard = None;
            return Some(Err("Lost the Ferry desktop app while the action was running. Look at the phone before trying again.".into()));
        }
        let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        if v["ok"] == true {
            Some(Ok(v))
        } else if v["fallback"] == true {
            if let Some(why) = v["error"].as_str() {
                crate::phone::set_hint(why);
            }
            None
        } else {
            Some(Err(v["error"].as_str().unwrap_or("the Ferry desktop app refused").to_string()))
        }
    }

    fn text(&self, tool: &str, args: Value, fb: impl FnOnce(&dyn Phone) -> Res) -> Res {
        match self.go(tool, args) {
            Some(r) => r.map(|v| v["text"].as_str().unwrap_or("").to_string()),
            None => fb(&*self.fallback),
        }
    }
}

impl Phone for Remote {
    fn devices(&self) -> Res {
        self.text("phone_devices", json!({}), |p| p.devices())
    }
    fn connect(&self, host: &str) -> Res {
        self.text("phone_connect", json!({"host": host}), |p| p.connect(host))
    }
    fn screenshot(&self) -> Result<Vec<u8>, String> {
        match self.go("phone_screenshot", json!({})) {
            Some(r) => base64::engine::general_purpose::STANDARD.decode(r?["image"].as_str().unwrap_or("")).map_err(|e| format!("bad picture from the phone: {e}")),
            None => self.fallback.screenshot(),
        }
    }
    fn ui(&self) -> Res {
        self.text("phone_ui", json!({}), |p| p.ui())
    }
    fn repeat_tap(&self, args: &Value) -> Res {
        self.text("phone_repeat_tap", args.clone(), |_| Err("Repeat tapping needs the Ferry app on the phone, linked.".into()))
    }
    fn repeat_stop(&self) -> Res {
        self.text("phone_repeat_stop", json!({}), |_| Err("Repeat tapping needs the Ferry app on the phone, linked.".into()))
    }
    fn idle(&self) -> Res {
        self.text("phone_idle", json!({}), |p| p.idle())
    }
    fn computer(&self, tool: &str, args: &Value) -> Result<Value, String> {
        self.go(tool, args.clone()).unwrap_or_else(|| Err("The computer tools need the Ferry app running on this computer.".into()))
    }
    fn talk(&self, tool: &str, args: &Value) -> Res {
        self.text(tool, args.clone(), |p| p.talk(tool, args))
    }
    fn hello(&self) {
        let mut guard = self.conn.lock().unwrap();
        if guard.is_none() {
            *guard = self.connect(); // no app running: the first action tries again
        }
    }
    fn wait(&self, text: &str, timeout_ms: u64) -> Option<Res> {
        match self.go("phone_wait", json!({"text": text, "timeout_ms": timeout_ms}))? {
            Ok(r) => Some(Ok(r["text"].as_str().unwrap_or("").to_string())),
            Err(e) if e.contains("unknown command") => None, // an older Ferry on the phone
            Err(e) => Some(Err(e)),
        }
    }
    fn tap(&self, x: i64, y: i64) -> Res {
        self.text("phone_tap", json!({"x": x, "y": y}), |p| p.tap(x, y))
    }
    fn swipe(&self, x1: i64, y1: i64, x2: i64, y2: i64, ms: i64) -> Res {
        self.text("phone_swipe", json!({"x1": x1, "y1": y1, "x2": x2, "y2": y2, "ms": ms}), |p| p.swipe(x1, y1, x2, y2, ms))
    }
    fn long_press(&self, x: i64, y: i64, ms: i64) -> Res {
        self.text("phone_long_press", json!({"x": x, "y": y, "ms": ms}), |p| p.long_press(x, y, ms))
    }
    fn drag(&self, x1: i64, y1: i64, x2: i64, y2: i64, ms: i64) -> Res {
        self.text("phone_drag", json!({"x1": x1, "y1": y1, "x2": x2, "y2": y2, "ms": ms}), |p| p.drag(x1, y1, x2, y2, ms))
    }
    fn type_text(&self, text: &str) -> Res {
        self.text("phone_type", json!({"text": text}), |p| p.type_text(text))
    }
    fn key(&self, key: &str) -> Res {
        self.text("phone_key", json!({"key": key}), |p| p.key(key))
    }
    fn open_app(&self, package: &str) -> Res {
        self.text("phone_open_app", json!({"package": package}), |p| p.open_app(package))
    }
    fn foreground(&self) -> Res {
        self.text("phone_foreground", json!({}), |p| p.foreground())
    }
    // The phone checks every agent command that arrives over the link. Only a fallback could skip the phone.
    fn guards_itself(&self) -> bool {
        self.fallback.guards_itself()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Adb;
    impl Phone for Adb {
        fn devices(&self) -> Res { Ok("adb".into()) }
        fn connect(&self, _: &str) -> Res { Ok("adb".into()) }
        fn screenshot(&self) -> Result<Vec<u8>, String> { Ok(vec![]) }
        fn ui(&self) -> Res { Ok("adb ui".into()) }
        fn tap(&self, _: i64, _: i64) -> Res { Ok("adb tap".into()) }
        fn swipe(&self, _: i64, _: i64, _: i64, _: i64, _: i64) -> Res { Ok("adb".into()) }
        fn drag(&self, _: i64, _: i64, _: i64, _: i64, _: i64) -> Res { Ok("adb".into()) }
        fn type_text(&self, _: &str) -> Res { Ok("adb".into()) }
        fn key(&self, _: &str) -> Res { Ok("adb".into()) }
        fn open_app(&self, _: &str) -> Res { Ok("adb".into()) }
        fn foreground(&self) -> Res { Ok("adb".into()) }
    }

    fn temp_home(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ferry-agents-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_call_waits_for_the_link_to_come_back() {
        let home = temp_home("wait");
        let hub = AgentHub::start(home.clone()).unwrap();
        let agent = Remote::new(home.clone(), Box::new(Adb));
        let late = hub.clone();
        let seen = thread::spawn(move || {
            thread::sleep(Duration::from_millis(120));
            fake_phone(&late)
        });
        // No link when the call is made; the phone shows up a moment later and the same call goes through.
        assert!(agent.ui().unwrap().contains("Sam"));
        drop(seen.join().unwrap());
        let log = fs::read_to_string(home.join("activity.log")).unwrap();
        assert!(log.contains("Phone link up (Test phone)"), "{log}");
        hub.lost("test reason".into());
        hub.set_link(None, "");
        assert!(fs::read_to_string(home.join("activity.log")).unwrap().contains("Phone link lost: test reason"));
    }

    #[test]
    fn asking_the_phone_keeps_your_own_fields() {
        let hub = AgentHub::start(temp_home("ask")).unwrap();
        let seen = fake_phone(&hub);
        let reply = hub.ask_phone(json!({"op": "photo", "photo": 42})).recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(reply["ok"], true);
        let sent = seen.lock().unwrap()[0].clone();
        // "id" belongs to the command, so anything else must travel under its own name.
        assert_eq!((&sent["photo"], &sent["who"]), (&json!(42), &json!("you")));
        assert_ne!(sent["id"], json!(42));
    }

    /// A phone and a computer joined by a real encrypted link on this machine. The phone answers every command.
    fn fake_phone(hub: &AgentHub) -> Arc<Mutex<Vec<Value>>> {
        let seen = Arc::new(Mutex::new(vec![]));
        let (id, secret) = ([1u8; 8], [2u8; 32]);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let phone = thread::spawn(move || Link::dial(addr, id, &secret, true, Duration::from_secs(2)).unwrap());
        let (s, _) = listener.accept().unwrap();
        let computer = Arc::new(Link::accept(s, &move |k| (*k == id).then_some(secret), false).unwrap());
        let phone = phone.join().unwrap();
        hub.set_link(Some(computer.clone()), "Test phone");
        let h = hub.clone();
        thread::spawn(move || {
            while let Ok((t, body)) = computer.recv() {
                match t {
                    ty::REPLY => h.on_reply(&body),
                    ty::EVENT => h.on_event(&body),
                    _ => {}
                }
            }
        });
        let log = seen.clone();
        thread::spawn(move || {
            while let Ok((t, body)) = phone.recv() {
                if t != ty::CMD {
                    continue;
                }
                let v: Value = serde_json::from_slice(&body).unwrap();
                log.lock().unwrap().push(v.clone());
                let result = if v["op"] == "ui" { "Sam [clickable] @ 100,200 #10,150,190,250\nBack @ 5,5 #0,0,10,10" } else { "ok" };
                phone.send(ty::REPLY, json!({"id": v["id"], "ok": true, "result": result}).to_string().as_bytes()).unwrap();
            }
        });
        seen
    }

    #[test]
    fn agent_calls_reach_the_phone_as_an_agent_and_get_outlined() {
        let home = temp_home("flow");
        let hub = AgentHub::start(home.clone()).unwrap();
        let seen = fake_phone(&hub);
        set_client_name("claude-code");
        let remote = Remote::new(home, Box::new(Adb));

        // Reading the screen teaches the hub where things are, and the agent gets clean text.
        assert_eq!(remote.ui().unwrap(), "Sam [clickable] @ 100,200\nBack @ 5,5");
        assert_eq!(hub.snapshot().agents[0].name, "Claude Code");

        // A tap shows an outline round "Sam" first, then runs.
        let h = hub.clone();
        let watcher = thread::spawn(move || {
            // Generous margin: under cargo's full parallel test load this thread can wait a while just to be scheduled.
            for _ in 0..150 {
                if let Some(p) = h.snapshot().preview {
                    return Some(p);
                }
                thread::sleep(Duration::from_millis(20));
            }
            None
        });
        assert_eq!(remote.tap(100, 200).unwrap(), "ok");
        let p = watcher.join().unwrap().expect("an outline must show before the tap");
        assert_eq!((p.label.as_str(), p.rect), ("Sam", Some([10, 150, 190, 250])));
        let sent = seen.lock().unwrap().clone();
        let tap = sent.iter().find(|v| v["op"] == "tap").unwrap();
        assert!(tap.get("who").is_none(), "agent commands must not claim to be you");
        assert_eq!(tap["agent"], "Claude Code");
        assert!(hub.snapshot().steps.iter().any(|s| s.text.starts_with("Tapped") && s.outcome == "done"));
    }

    #[test]
    fn pause_stop_and_take_over_hold_agents_back() {
        let home = temp_home("hold");
        let hub = AgentHub::start(home.clone()).unwrap();
        let seen = fake_phone(&hub);
        let remote = Remote::new(home.clone(), Box::new(Adb));
        remote.ui().unwrap();
        let id = hub.snapshot().agents[0].id;
        hub.pause(id, true);
        assert!(remote.key("ENTER").unwrap_err().contains("paused"));
        hub.pause(id, false);
        hub.stop(id);
        assert!(remote.key("ENTER").unwrap_err().contains("stopped"));
        hub.resume(id);
        hub.take_over(true);
        assert!(remote.key("ENTER").unwrap_err().contains("took over"));
        hub.take_over(false);
        assert_eq!(remote.key("ENTER").unwrap(), "ok");
        fs::write(home.join("READONLY"), "").unwrap();
        assert!(remote.key("ENTER").unwrap_err().contains("Read-only"));
        assert_eq!(remote.ui().unwrap().lines().count(), 2, "looking is still fine");
        fs::write(home.join("STOP"), "").unwrap();
        assert!(remote.ui().unwrap_err().contains("Kill switch"));
        let keys = seen.lock().unwrap().iter().filter(|v| v["op"] == "key").count();
        assert_eq!(keys, 1, "refused calls must never reach the phone");
    }

    /// Both ends of a real encrypted link on this machine: (computer, phone).
    fn link_pair() -> (Arc<Link>, Link) {
        let (id, secret) = ([3u8; 8], [4u8; 32]);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let phone = thread::spawn(move || Link::dial(addr, id, &secret, true, Duration::from_secs(2)).unwrap());
        let (s, _) = listener.accept().unwrap();
        let computer = Arc::new(Link::accept(s, &move |k| (*k == id).then_some(secret), false).unwrap());
        let phone = phone.join().unwrap();
        phone.set_recv_timeout(Some(Duration::from_secs(5)));
        (computer, phone)
    }

    #[test]
    fn stop_pause_and_take_over_deny_waiting_approvals() {
        let hub = AgentHub::start(temp_home("deny")).unwrap();
        let (computer, phone) = link_pair();
        hub.set_link(Some(computer), "Test phone");
        hub.0.st.lock().unwrap().snap.agents.push(AgentInfo { id: 1, name: "Claude Code".into(), paused: false, stopped: false, task: String::new(), busy: true, last: Instant::now(), key: None });
        let ask = |id: u64| hub.on_event(json!({"e": "ask", "id": id, "agent": "Claude Code", "title": "Send?", "detail": "d"}).to_string().as_bytes());
        let cancelled = |agent: &str| {
            let (t, body) = phone.recv().unwrap();
            let v: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!((t, &v["op"], &v["agent"], &v["who"]), (ty::CMD, &json!("cancel"), &json!(agent), &json!("you")));
        };
        let denied = |id: u64| {
            let (t, body) = phone.recv().unwrap();
            assert_eq!(t, ty::ANSWER);
            assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), json!({"id": id, "allow": false}));
        };

        ask(1);
        hub.stop(1);
        cancelled("Claude Code");
        denied(1);
        ask(2); // arrives after Stop
        denied(2);
        hub.resume(1);
        ask(3);
        hub.pause(1, true);
        cancelled("Claude Code");
        denied(3);
        hub.resume(1);
        ask(4);
        hub.take_over(true);
        cancelled("");
        denied(4);
        assert!(hub.snapshot().asks.is_empty());
    }

    #[test]
    fn a_silent_phone_is_dropped_and_a_live_one_is_kept() {
        let hub = AgentHub::start(temp_home("dead")).unwrap();
        let (computer, phone) = link_pair();
        let h = hub.clone();
        let serving = thread::spawn(move || h.serve_link(crate::pairing::Ready { link: computer, phone: "Test phone".into() }));
        // Answering pings keeps the link up well past the deadline...
        let until = Instant::now() + DEAD_AFTER * 2;
        while Instant::now() < until {
            let (t, body) = phone.recv().unwrap();
            if t == ty::PING {
                phone.send(ty::PONG, &body).unwrap();
            }
        }
        assert!(hub.snapshot().phone_linked);
        // ...and going quiet ends it.
        let quiet = Instant::now();
        serving.join().unwrap();
        assert!(!hub.snapshot().phone_linked);
        assert!(quiet.elapsed() < DEAD_AFTER * 3);
    }

    #[test]
    fn no_hub_or_no_link_means_adb() {
        let home = temp_home("none");
        assert_eq!(Remote::new(home.clone(), Box::new(Adb)).tap(1, 1).unwrap(), "adb tap");
        let hub = AgentHub::start(home.clone()).unwrap(); // a hub, but no phone linked (a USB-only session)
        assert_eq!(Remote::new(home, Box::new(Adb)).tap(1, 1).unwrap(), "adb tap");
        assert!(hub.snapshot().steps.is_empty());
    }

    #[test]
    fn registered_agents_get_only_their_permissions() {
        let home = temp_home("scopes");
        let hub = AgentHub::start(home.clone()).unwrap();
        let seen = fake_phone(&hub);
        let token = registry::add(&home, "scout", &["ui.inspect"]).unwrap();
        let agent = |t: &str| Remote::new(home.clone(), Box::new(Adb)).with_token(t);
        let scout = agent(&token);

        assert!(scout.ui().is_ok());
        assert!(scout.tap(1, 1).unwrap_err().contains("ui.interact"));
        assert!(scout.key("HOME").unwrap_err().contains("ui.interact"));
        assert!(scout.screenshot().unwrap_err().contains("screen.capture"));
        assert_eq!(seen.lock().unwrap().len(), 1, "refused calls never reach the phone");
        assert_eq!(seen.lock().unwrap()[0]["agent"], "scout", "the phone sees the registered name");
        assert!(agent("not-a-token").ui().unwrap_err().contains("not registered"));

        // Unregistered agents keep working until you require registration.
        let anonymous = Remote::new(home.clone(), Box::new(Adb));
        assert!(anonymous.ui().is_ok());
        registry::require(&home, true).unwrap();
        assert!(anonymous.ui().unwrap_err().contains("only registered"));
        assert!(scout.ui().is_ok());

        // Removing takes effect on a connection that is already open.
        registry::remove(&home, "scout").unwrap();
        assert!(scout.ui().unwrap_err().contains("removed"));
        assert!(fs::read_to_string(home.join("actions.log")).unwrap().contains("scout phone_tap [refused"));
    }

    #[test]
    fn long_press_and_drag_reach_the_phone() {
        let home = temp_home("gesture");
        let hub = AgentHub::start(home.clone()).unwrap();
        let seen = fake_phone(&hub);
        let remote = Remote::new(home, Box::new(Adb));
        remote.long_press(10, 20, 900).unwrap();
        remote.drag(1, 2, 3, 4, 500).unwrap();
        let sent = seen.lock().unwrap().clone();
        let ops: Vec<_> = sent.iter().map(|v| (v["op"].as_str().unwrap().to_string(), v["x1"].as_i64(), v["x2"].as_i64(), v["ms"].as_i64())).collect();
        assert_eq!(ops, [("swipe".to_string(), Some(10), Some(10), Some(900)), ("drag".to_string(), Some(1), Some(3), Some(500))]);
        assert!(sent.iter().all(|v| v.get("who").is_none()));
    }

    #[test]
    fn a_protected_app_is_reported_to_agents_until_it_goes() {
        let home = temp_home("protected");
        let hub = AgentHub::start(home.clone()).unwrap();
        let _seen = fake_phone(&hub);
        let remote = Remote::new(home, Box::new(Adb));
        hub.on_event(br#"{"e":"protected","on":true,"app":"com.example.bank"}"#);
        assert_eq!(hub.snapshot().protected.as_deref(), Some("com.example.bank"));
        assert!(remote.devices().unwrap().contains("protected_application_active: com.example.bank"));
        hub.on_event(br#"{"e":"protected","on":false}"#);
        assert!(hub.snapshot().protected.is_none() && !remote.devices().unwrap().contains("protected"));
    }

    #[test]
    fn without_a_link_the_default_refuses_and_touches_nothing() {
        let home = temp_home("nolink");
        let remote = Remote::new(home.clone(), Box::new(crate::phone::NoLink));
        assert!(remote.tap(1, 1).unwrap_err().contains("No phone is linked"));
        let _hub = AgentHub::start(home.clone()).unwrap(); // a desktop app, but no phone
        let remote = Remote::new(home, Box::new(crate::phone::NoLink));
        assert!(remote.screenshot().unwrap_err().contains("No phone is linked"));
    }

    #[test]
    fn with_no_phone_the_agent_is_told_the_one_real_reason() {
        let home = temp_home("hint");
        let hub = AgentHub::start(home.clone()).unwrap();
        hub.set_hint("Cannot reach the paired phone \"Redmi\". Ferry is not open on the phone.".into());
        let remote = Remote::new(home, Box::new(crate::phone::NoLink));
        let said = remote.tap(1, 1).unwrap_err();
        assert!(said.contains("No phone is linked") && said.contains("Cannot reach the paired phone \"Redmi\""), "{said}");
        assert!(remote.devices().unwrap().contains("Ferry is not open on the phone"));
    }

    #[test]
    fn a_wrong_token_is_turned_away() {
        let home = temp_home("token");
        let hub = AgentHub::start(home).unwrap();
        let mut s = TcpStream::connect(("127.0.0.1", hub.port())).unwrap();
        writeln!(s, r#"{{"t":"hello","token":"nope","name":"x"}}"#).unwrap();
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line).unwrap();
        assert!(line.contains("bad token"));
        assert!(hub.snapshot().agents.is_empty());
    }

    #[test]
    fn agents_have_no_way_to_move_files_or_the_clipboard() {
        for tool in ["phone_send_file", "phone_get_file", "phone_clipboard", "phone_set_clipboard", "phone_pull", "phone_push"] {
            assert!(plan(tool, &json!({"path": "/x", "text": "y"})).is_err(), "{tool} must not exist");
        }
    }

    #[test]
    fn texts_and_calls_reach_the_phone_as_their_own_ops() {
        assert_eq!(plan("phone_messages", &json!({})).unwrap().0["op"], "sms_threads");
        assert_eq!(plan("phone_messages", &json!({"number": "+15550100"})).unwrap().0["address"], "+15550100");
        let (op, ..) = plan("phone_send_message", &json!({"number": "+15550100", "text": "hi"})).unwrap();
        assert_eq!((op["op"].as_str(), op["text"].as_str()), (Some("sms_send"), Some("hi")));
        assert!(plan("phone_send_message", &json!({"number": "+15550100"})).is_err(), "a text needs its words");
        assert_eq!(plan("phone_hang_up", &json!({})).unwrap().0["op"], "call_end");
        for bad in ["**21*5550100#", "*#06#", "", "+", "555 0100", "12+34"] {
            assert!(plan("phone_call", &json!({"number": bad})).is_err(), "{bad:?} must be refused");
            assert!(plan("phone_send_message", &json!({"number": bad, "text": "x"})).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn the_computer_is_off_limits_until_the_person_turns_it_on() {
        let home = temp_home("computer");
        let _hub = AgentHub::start(home.clone()).unwrap();
        set_client_name("claude-code");
        let remote = Remote::new(home.clone(), Box::new(Adb));
        let why = remote.computer("computer_click", &json!({"x": 1, "y": 1})).unwrap_err();
        assert!(why.contains("Let agents use this computer"), "{why}");
        // Switched on but in Read-only mode: looking is allowed, touching is not (nothing is clicked in this test).
        std::fs::write(home.join(COMPUTER_ON), "").unwrap();
        std::fs::write(home.join("READONLY"), "").unwrap();
        let why = remote.computer("computer_key", &json!({"key": "enter"})).unwrap_err();
        assert!(why.contains("Read-only"), "{why}");
    }
}
