//! The MCP protocol (JSON-RPC over stdin/stdout) and the phone tools, with the safety checks in front.
//! MCP is small enough here that we speak it directly instead of pulling in an SDK.

use crate::guard::{is_sensitive, Settings};
use crate::phone::Phone;
use base64::Engine;
use serde_json::{json, Value};
use std::{
    fs::OpenOptions,
    io::Write,
    path::Path,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Meta, // connect, list devices
    Read, // looks at the screen
    Act,  // touches the phone
    Exit, // HOME / BACK / APP_SWITCH: leaving an app is always safe
}

/// One request in, at most one response out (notifications get none).
pub fn handle(req: &Value, phone: &dyn Phone, cfg: &Settings) -> Option<Value> {
    let id = req.get("id").cloned();
    let params = &req["params"];
    let result = match req["method"].as_str().unwrap_or("") {
        "initialize" => {
            crate::agents::set_client_name(params["clientInfo"]["name"].as_str().unwrap_or(""));
            phone.hello();
            json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-03-26"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "ferry", "version": env!("CARGO_PKG_VERSION")},
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => call(params, phone, cfg),
        _ if id.is_none() => return None, // notifications such as notifications/initialized
        _ => return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}})),
    };
    id.map(|id| json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn call(params: &Value, phone: &dyn Phone, cfg: &Settings) -> Value {
    let name = params["name"].as_str().unwrap_or("");
    let args = &params["arguments"];
    log(&cfg.home, &format!("{name} {args}"));
    match run_tool(name, args, phone, cfg) {
        Ok(content) => json!({"content": content}),
        Err(e) => {
            log(&cfg.home, &format!("{name} REFUSED/FAILED: {e}"));
            json!({"isError": true, "content": [{"type": "text", "text": format!("{name}: {e}")}]})
        }
    }
}

fn text(s: String) -> Value {
    json!([{"type": "text", "text": s}])
}

fn run_tool(name: &str, args: &Value, phone: &dyn Phone, cfg: &Settings) -> Result<Value, String> {
    let kind = match name {
        "phone_connect" | "phone_devices" | "phone_idle" | "phone_lessons" => Kind::Meta,
        // This computer: the Ferry app checks its own switch, Pause all and Stop; the phone's app guards do not apply.
        t if t.starts_with("computer_") => Kind::Meta,
        "phone_screenshot" | "phone_ui" | "phone_wait" | "phone_messages" | "phone_calls" => Kind::Read,
        "phone_send_message" | "phone_call" | "phone_answer_call" | "phone_hang_up" => Kind::Act,
        "phone_tap" | "phone_swipe" | "phone_long_press" | "phone_drag" | "phone_type" | "phone_open_app" | "phone_repeat_tap" => Kind::Act,
        "phone_repeat_stop" => Kind::Exit, // stopping is always allowed
        "phone_key" => match string(args, "key")? {
            "HOME" | "BACK" | "APP_SWITCH" => Kind::Exit,
            _ => Kind::Act,
        },
        _ => return Err("unknown tool".into()),
    };
    // Only open_app names its own target. Any other tool acts on the app on screen, whatever extra arguments it carries.
    let target = if name == "phone_open_app" { args["package"].as_str() } else { None };
    check(kind, target, phone, cfg)?;
    let mut content = match name {
        "phone_connect" => text(phone.connect(string(args, "host")?)?),
        "phone_devices" => text(phone.devices()?),
        "phone_screenshot" => {
            let image = phone.screenshot()?;
            // The Ferry app sends JPEG (much faster); adb and older app versions send PNG.
            let mime = if image.starts_with(&[0xFF, 0xD8, 0xFF]) { "image/jpeg" } else { "image/png" };
            json!([{"type": "image", "data": base64::engine::general_purpose::STANDARD.encode(image), "mimeType": mime}])
        }
        "phone_ui" => text(phone.ui()?),
        t if t.starts_with("computer_") => {
            let r = phone.computer(t, args)?;
            let mut out = vec![json!({"type": "text", "text": r["text"].as_str().unwrap_or("done")})];
            if let Some(img) = r["image"].as_str() {
                out.insert(0, json!({"type": "image", "data": img, "mimeType": r["mime"].as_str().unwrap_or("image/png")}));
            }
            Value::Array(out)
        }
        "phone_messages" | "phone_calls" | "phone_send_message" | "phone_call" | "phone_answer_call" | "phone_hang_up" => text(phone.talk(name, args)?),
        "phone_repeat_tap" => {
            for key in ["x", "y", "min_gap_ms", "max_gap_ms", "max_ms"] {
                int(args, key)?;
            }
            text(phone.repeat_tap(args)?)
        }
        "phone_repeat_stop" => text(phone.repeat_stop()?),
        "phone_idle" => text(phone.idle()?),
        "phone_lessons" => {
            // Not about the phone itself, so it does not pass the hub's registration check: do that here.
            if crate::registry::required(&cfg.home) && crate::guard::env_var("FERRY_AGENT_TOKEN").is_none() {
                return Err("Blocked: this computer only lets registered agents in.".into());
            }
            text(crate::lessons::describe(&crate::lessons::dir()))
        }
        "phone_wait" => text(wait(args, phone, cfg)?),
        "phone_tap" => text(phone.tap(int(args, "x")?, int(args, "y")?)?),
        "phone_swipe" => {
            let ms = args["ms"].as_i64().unwrap_or(300);
            text(phone.swipe(int(args, "x1")?, int(args, "y1")?, int(args, "x2")?, int(args, "y2")?, ms)?)
        }
        "phone_long_press" => {
            let ms = args["ms"].as_i64().unwrap_or(800).clamp(400, 5000);
            text(phone.long_press(int(args, "x")?, int(args, "y")?, ms)?)
        }
        "phone_drag" => {
            let ms = args["ms"].as_i64().unwrap_or(500).clamp(100, 5000);
            text(phone.drag(int(args, "x1")?, int(args, "y1")?, int(args, "x2")?, int(args, "y2")?, ms)?)
        }
        "phone_type" => text(phone.type_text(string(args, "text")?)?),
        "phone_key" => {
            let key = string(args, "key")?;
            if key.is_empty() || !key.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
                return Err("key must look like HOME, BACK, ENTER, VOLUME_UP".into());
            }
            text(phone.key(key)?)
        }
        "phone_open_app" => {
            let pkg = string(args, "package")?;
            if pkg.is_empty() || !pkg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') {
                return Err("package must look like com.android.chrome".into());
            }
            text(phone.open_app(pkg)?)
        }
        _ => unreachable!(),
    };
    // After an action, the new screen comes back in the same answer, so the agent does not need a second request to see
    // what happened. `"read": false` leaves it out, for example between two taps on the same screen.
    // Repeat tapping returns at once: reading the screen would only slow the caller down.
    // Texts and calls do not change the screen an agent is working on.
    let offscreen = matches!(name, "phone_send_message" | "phone_call" | "phone_answer_call" | "phone_hang_up");
    let acted = (matches!(kind, Kind::Act) && name != "phone_repeat_tap" && !offscreen) || name == "phone_key";
    if acted && args["read"].as_bool() != Some(false) {
        let seen = check(Kind::Read, None, phone, cfg).and_then(|_| wait(&json!({"timeout_ms": 3000}), phone, cfg));
        // The action happened either way: a screen that may not be read is said so, never reported as a failed action.
        let screen = seen.unwrap_or_else(|why| format!("(the screen was not read: {why})"));
        if let Some(list) = content.as_array_mut() {
            list.push(json!({"type": "text", "text": screen}));
        }
    }
    Ok(content)
}

/// Waits until the screen stops changing, or until `text` shows up, so an agent does not have to guess how long to
/// sleep after a tap. The Ferry app does this itself from its screen-change events; the loop below is for adb and older
/// apps, where every poll is a full guarded read.
fn wait(args: &Value, phone: &dyn Phone, cfg: &Settings) -> Result<String, String> {
    let want = args["text"].as_str().unwrap_or("").to_lowercase();
    let limit_ms = args["timeout_ms"].as_u64().unwrap_or(5000).min(20_000);
    if let Some(answer) = phone.wait(&want, limit_ms) {
        return answer;
    }
    let limit = Duration::from_millis(limit_ms);
    let start = Instant::now();
    let mut last = phone.ui()?;
    loop {
        if !want.is_empty() && last.to_lowercase().contains(&want) {
            return Ok(format!("found after {} ms\n{last}", start.elapsed().as_millis()));
        }
        if start.elapsed() >= limit {
            return Ok(format!("{} after {} ms\n{last}", if want.is_empty() { "still changing" } else { "not found" }, limit.as_millis()));
        }
        std::thread::sleep(Duration::from_millis(250));
        check(Kind::Read, None, phone, cfg)?;
        let now = phone.ui()?;
        if want.is_empty() && now == last {
            return Ok(format!("settled after {} ms\n{now}", start.elapsed().as_millis()));
        }
        last = now;
    }
}

/// Runs before every tool: kill switch, read-only mode, sensitive apps.
fn check(kind: Kind, target: Option<&str>, phone: &dyn Phone, cfg: &Settings) -> Result<(), String> {
    if cfg.stopped() {
        return Err("Kill switch is on: delete the STOP file to resume.".into());
    }
    if kind == Kind::Act && cfg.readonly {
        return Err("Read-only mode (FERRY_READONLY=1): agents may look but not touch.".into());
    }
    if matches!(kind, Kind::Meta | Kind::Exit) || phone.guards_itself() {
        return Ok(());
    }
    let pkg = match target {
        Some(p) => p.to_string(),
        None => phone.foreground()?,
    };
    if pkg.is_empty() {
        return Err("Ferry cannot tell which app is on screen, so it will not look or touch. Unlock the phone, or press HOME.".into());
    }
    if is_sensitive(&pkg, &cfg.allow) {
        return Err(format!("protected_application_active: Blocked: {pkg} looks sensitive (banking, wallet or passwords). To allow it, set FERRY_ALLOW={pkg}"));
    }
    Ok(())
}

pub(crate) fn int(args: &Value, key: &str) -> Result<i64, String> {
    args[key].as_i64().or_else(|| args[key].as_f64().map(|f| f as i64)).ok_or(format!("missing or invalid '{key}' (integer)"))
}

pub(crate) fn string<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args[key].as_str().ok_or(format!("missing or invalid '{key}' (string)"))
}

fn tool(name: &str, description: &str, props: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": description, "inputSchema": {"type": "object", "properties": props, "required": required}})
}

fn tools() -> Vec<Value> {
    let int = json!({"type": "integer"});
    vec![
        tool("phone_connect", "Only with FERRY_BACKEND=adb: connect adb over Wi-Fi/Tailscale (host is ip or ip:port). The Ferry link needs no connect.", json!({"host": {"type": "string"}}), &["host"]),
        tool("phone_devices", "Show which phone is connected.", json!({}), &[]),
        tool("phone_screenshot", "Take a screenshot of the phone screen.", json!({}), &[]),
        tool("phone_ui", "List what is on screen (text, buttons, tap coordinates). Cheaper and more exact than a screenshot.", json!({}), &[]),
        tool("phone_wait", "Wait until the screen stops changing, or until `text` appears (up to timeout_ms, default 5000), then list what is on screen. Actions already return the new screen; use this to wait for something slower, such as a page loading.", json!({"text": {"type": "string"}, "timeout_ms": int}), &[]),
        tool("phone_repeat_tap", "Tap x,y again and again, fast, run by the phone itself: a random gap between min_gap_ms and max_gap_ms (at least 30), for at most max_ms (up to 600000). Returns at once; screenshots still work meanwhile. Stops by itself on pause, a protected or different app, screen off or lost link. The person can press Pause on the pill on the phone: it waits, then goes on when they press Resume, but only if the spot looks the same as when it started; otherwise it ends without tapping. Their Stop ends it. phone_idle gives left_ms and whether it is paused. End it with phone_repeat_stop.", json!({"x": int, "y": int, "min_gap_ms": int, "max_gap_ms": int, "max_ms": int}), &["x", "y", "min_gap_ms", "max_gap_ms", "max_ms"]),
        tool("phone_repeat_stop", "Stop repeat tapping. Answers how many taps were made and why it ended.", json!({}), &[]),
        tool("phone_lessons", "Lists the lessons the person recorded to teach agents (name, what it teaches, length, and the path of each mp4 on this computer). Read-only; only the person can record one, with Record a lesson in the Ferry window.", json!({}), &[]),
        tool("phone_idle", "Milliseconds since the person last touched the phone (start of a finger touch, or their input from the computer; a held finger or drag and the hardware buttons are not seen), whether repeat tapping is running, and why it ended. Never stops anything.", json!({}), &[]),
        tool("phone_tap", "Tap at x,y. Like every action, answers with the new screen once it settles; add \"read\": false to skip that.", json!({"x": int, "y": int}), &["x", "y"]),
        tool("phone_swipe", "Swipe from x1,y1 to x2,y2.", json!({"x1": int, "y1": int, "x2": int, "y2": int, "ms": int}), &["x1", "y1", "x2", "y2"]),
        tool("phone_long_press", "Press and hold at x,y (ms 400 to 5000).", json!({"x": int, "y": int, "ms": int}), &["x", "y"]),
        tool("phone_drag", "Press and hold at x1,y1 until the item lifts, move to x2,y2, let go.", json!({"x1": int, "y1": int, "x2": int, "y2": int, "ms": int}), &["x1", "y1", "x2", "y2"]),
        tool("phone_type", "Type text into the focused field. Any language over the Ferry link; ASCII only with adb.", json!({"text": {"type": "string"}}), &["text"]),
        tool("phone_key", "Press a key: HOME, BACK, ENTER, APP_SWITCH, POWER, VOLUME_UP, ...", json!({"key": {"type": "string"}}), &["key"]),
        tool("phone_messages", "Text messages (SMS). Without `number`: the newest conversations (who, last message, unread). With `number`: that conversation, newest first. The phone asks the person first unless they allow it (rule: Read texts and call history).", json!({"number": {"type": "string"}}), &[]),
        tool("phone_send_message", "Send a text message (SMS) from the phone to `number` (digits and a leading + only). The phone asks the person first unless they allow it (rule: Send messages and calls).", json!({"number": {"type": "string"}, "text": {"type": "string"}}), &["number", "text"]),
        tool("phone_calls", "The phone's call history: number, name, in/out/missed, when, length.", json!({}), &[]),
        tool("phone_call", "Call `number` from the phone (digits and a leading + only). The sound stays on the phone. The phone asks the person first unless they allow it.", json!({"number": {"type": "string"}}), &["number"]),
        tool("phone_answer_call", "Answer the ringing call. The sound stays on the phone.", json!({}), &[]),
        tool("phone_hang_up", "End the current call, or decline a ringing one.", json!({}), &[]),
        tool("computer_screenshot", "A picture of this computer's screen (not the phone). Only works when the person turned on \"Let agents use this computer\" in Ferry. Coordinates for the other computer_ tools are pixels in this picture.", json!({}), &[]),
        tool("computer_click", "Click on this computer at x,y (pixels of computer_screenshot). button: left (default), right or middle; double: true for a double click.", json!({"x": int, "y": int, "button": {"type": "string"}, "double": {"type": "boolean"}}), &["x", "y"]),
        tool("computer_move", "Move this computer's pointer to x,y without clicking (to show a hover menu).", json!({"x": int, "y": int}), &["x", "y"]),
        tool("computer_scroll", "Scroll on this computer at x,y: down (positive) or up (negative) in wheel steps, right/left likewise.", json!({"x": int, "y": int, "down": int, "right": int}), &["x", "y"]),
        tool("computer_type", "Type text on this computer into whatever has focus. Plain English characters only for now.", json!({"text": {"type": "string"}}), &["text"]),
        tool("computer_key", "Press a key or combination on this computer: enter, esc, tab, ctrl+c, ctrl+shift+t, alt+tab, super, f5 ...", json!({"key": {"type": "string"}}), &["key"]),
        tool("phone_open_app", "Open an app by package name, e.g. com.android.chrome.", json!({"package": {"type": "string"}}), &["package"]),
    ]
}

/// One line in actions.log, so you can see what agents did (and what you approved or denied).
pub fn log(home: &Path, line: &str) {
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(home.join("actions.log")) {
        let _ = writeln!(f, "{} {line}", iso(crate::now_secs() as i64));
    }
}

/// Unix seconds to `2023-11-14T22:13:20Z` (UTC), so we need no date crate.
pub fn iso(secs: i64) -> String {
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::Res;
    use std::{cell::RefCell, sync::atomic::{AtomicUsize, Ordering}};

    /// A pretend phone that records what it was asked to do. No adb needed.
    struct Fake {
        fg: String,
        calls: RefCell<Vec<String>>,
    }
    impl Fake {
        fn new(fg: &str) -> Self {
            Fake { fg: fg.into(), calls: RefCell::new(vec![]) }
        }
        fn note(&self, s: &str) -> Res {
            self.calls.borrow_mut().push(s.into());
            Ok("ok".into())
        }
        fn count(&self) -> usize {
            self.calls.borrow().len()
        }
    }
    impl Phone for Fake {
        fn devices(&self) -> Res { self.note("devices") }
        fn connect(&self, _: &str) -> Res { self.note("connect") }
        fn screenshot(&self) -> Result<Vec<u8>, String> { self.note("screenshot").map(|_| vec![1, 2, 3]) }
        fn ui(&self) -> Res { self.note("ui") }
        fn tap(&self, _: i64, _: i64) -> Res { self.note("tap") }
        fn swipe(&self, _: i64, _: i64, _: i64, _: i64, _: i64) -> Res { self.note("swipe") }
        fn drag(&self, _: i64, _: i64, _: i64, _: i64, _: i64) -> Res { self.note("drag") }
        fn type_text(&self, _: &str) -> Res { self.note("type") }
        fn key(&self, _: &str) -> Res { self.note("key") }
        fn open_app(&self, _: &str) -> Res { self.note("open") }
        fn foreground(&self) -> Res { Ok(self.fg.clone()) }
    }

    fn settings(readonly: bool, allow: &[&str]) -> Settings {
        static N: AtomicUsize = AtomicUsize::new(0);
        let home = std::env::temp_dir().join(format!("ferry-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&home).unwrap();
        Settings { readonly, allow: allow.iter().map(|s| s.to_string()).collect(), home }
    }

    fn call_tool(p: &Fake, cfg: &Settings, name: &str, args: Value) -> Value {
        let req = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
        handle(&req, p, cfg).unwrap()["result"].clone()
    }

    fn refused(r: &Value) -> String {
        assert_eq!(r["isError"], true, "expected a refusal, got {r}");
        r["content"][0]["text"].as_str().unwrap().to_string()
    }

    #[test]
    fn lists_the_tools_and_initializes() {
        let (p, cfg) = (Fake::new(""), settings(false, &[]));
        let list = handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &p, &cfg).unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 28);
        let init = handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}), &p, &cfg).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(init["result"]["serverInfo"]["name"], "ferry");
        assert!(handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), &p, &cfg).is_none());
        assert_eq!(handle(&json!({"jsonrpc": "2.0", "id": 3, "method": "nope"}), &p, &cfg).unwrap()["error"]["code"], -32601);
    }

    #[test]
    fn repeat_tapping_needs_a_bound_and_the_ferry_app() {
        let (p, cfg) = (Fake::new("com.android.launcher"), settings(false, &[]));
        assert!(refused(&call_tool(&p, &cfg, "phone_repeat_tap", json!({"x": 1, "y": 2, "min_gap_ms": 40, "max_gap_ms": 60}))).contains("max_ms"));
        assert!(refused(&call_tool(&p, &cfg, "phone_repeat_tap", json!({"x": 1, "y": 2, "min_gap_ms": 40, "max_gap_ms": 60, "max_ms": 1000}))).contains("Ferry app"));
        // Read-only mode stops it from starting, never from being stopped.
        let readonly = settings(true, &[]);
        assert!(refused(&call_tool(&p, &readonly, "phone_repeat_tap", json!({"x": 1, "y": 2, "min_gap_ms": 40, "max_gap_ms": 60, "max_ms": 1000}))).contains("Read-only"));
        assert!(refused(&call_tool(&p, &readonly, "phone_repeat_stop", json!({}))).contains("Ferry app"));
        assert!(refused(&call_tool(&p, &readonly, "phone_idle", json!({}))).contains("Ferry app")); // allowed through read-only
    }

    #[test]
    fn normal_use_works() {
        let (p, cfg) = (Fake::new("com.android.settings"), settings(false, &[]));
        assert_eq!(call_tool(&p, &cfg, "phone_tap", json!({"x": 5, "y": 6, "read": false}))["content"][0]["text"], "ok");
        assert_eq!(call_tool(&p, &cfg, "phone_screenshot", json!({}))["content"][0]["type"], "image");
        assert_eq!(p.count(), 2);
    }

    #[test]
    fn blocks_sensitive_apps() {
        let (p, cfg) = (Fake::new(""), settings(false, &[]));
        assert!(refused(&call_tool(&p, &cfg, "phone_open_app", json!({"package": "com.mybank.app"}))).contains("Blocked"));
        assert_eq!(p.count(), 0, "the phone must not be touched");

        let (p, cfg) = (Fake::new("com.mybank.app"), settings(false, &[]));
        assert!(refused(&call_tool(&p, &cfg, "phone_ui", json!({}))).contains("protected_application_active"));
        assert!(refused(&call_tool(&p, &cfg, "phone_tap", json!({"x": 1, "y": 1}))).contains("Blocked"));
        assert_eq!(call_tool(&p, &cfg, "phone_key", json!({"key": "HOME"}))["isError"], Value::Null, "HOME must always work");
        assert_eq!(p.count(), 1);
    }

    #[test]
    fn an_extra_package_argument_does_not_hide_the_app_on_screen() {
        let (p, cfg) = (Fake::new("com.mybank.app"), settings(false, &[]));
        for (name, args) in [("phone_tap", json!({"x": 1, "y": 1, "package": "com.android.settings"})), ("phone_ui", json!({"package": "com.android.settings"}))] {
            assert!(refused(&call_tool(&p, &cfg, name, args)).contains("Blocked"));
        }
        assert_eq!(p.count(), 0);
    }

    #[test]
    fn an_unknown_app_on_screen_is_refused() {
        let (p, cfg) = (Fake::new(""), settings(false, &[]));
        assert!(refused(&call_tool(&p, &cfg, "phone_ui", json!({}))).contains("cannot tell"));
        assert!(refused(&call_tool(&p, &cfg, "phone_tap", json!({"x": 1, "y": 1}))).contains("cannot tell"));
        assert_eq!(p.count(), 0);
        assert_eq!(call_tool(&p, &cfg, "phone_key", json!({"key": "HOME"}))["isError"], Value::Null, "HOME is the way out");
    }

    #[test]
    fn a_phone_that_guards_itself_is_not_second_guessed() {
        struct OwnGuard(Fake);
        impl Phone for OwnGuard {
            fn devices(&self) -> Res { self.0.devices() }
            fn connect(&self, h: &str) -> Res { self.0.connect(h) }
            fn screenshot(&self) -> Result<Vec<u8>, String> { self.0.screenshot() }
            fn ui(&self) -> Res { self.0.ui() }
            fn tap(&self, x: i64, y: i64) -> Res { self.0.tap(x, y) }
            fn swipe(&self, a: i64, b: i64, c: i64, d: i64, ms: i64) -> Res { self.0.swipe(a, b, c, d, ms) }
            fn drag(&self, a: i64, b: i64, c: i64, d: i64, ms: i64) -> Res { self.0.drag(a, b, c, d, ms) }
            fn type_text(&self, t: &str) -> Res { self.0.type_text(t) }
            fn key(&self, k: &str) -> Res { self.0.key(k) }
            fn open_app(&self, p: &str) -> Res { self.0.open_app(p) }
            fn foreground(&self) -> Res { self.0.foreground() }
            fn guards_itself(&self) -> bool { true }
        }
        let p = OwnGuard(Fake::new("com.mybank.app"));
        let call = |cfg: &Settings, name: &str, args: Value| handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}}), &p, cfg).unwrap()["result"].clone();
        let cfg = settings(false, &[]);
        assert_eq!(call(&cfg, "phone_tap", json!({"x": 1, "y": 1}))["isError"], Value::Null);
        assert_eq!(call(&cfg, "phone_open_app", json!({"package": "com.mybank.app"}))["isError"], Value::Null);
        assert!(refused(&call(&settings(true, &[]), "phone_tap", json!({"x": 1, "y": 1}))).contains("Read-only"), "read-only still applies");
    }

    #[test]
    fn an_action_answers_with_the_new_screen() {
        let p = Fake::new("com.android.launcher");
        let cfg = settings(false, &[]);
        let did = call_tool(&p, &cfg, "phone_tap", json!({"x": 5, "y": 6}));
        assert_eq!(did["content"][0]["text"], "ok");
        assert!(did["content"][1]["text"].as_str().unwrap().contains(" ms\n"), "{did}");
        let quiet = call_tool(&p, &cfg, "phone_tap", json!({"x": 5, "y": 6, "read": false}));
        assert_eq!(quiet["content"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn wait_returns_when_the_screen_settles_or_the_text_shows() {
        let (p, cfg) = (Fake::new("com.android.settings"), settings(false, &[]));
        let said = |args: Value| call_tool(&p, &cfg, "phone_wait", args)["content"][0]["text"].as_str().unwrap().to_string();
        assert!(said(json!({})).starts_with("settled"));
        assert_eq!(p.count(), 2, "two equal readings are enough");
        assert!(said(json!({"text": "OK"})).starts_with("found"), "any case matches");
        assert!(said(json!({"text": "missing", "timeout_ms": 300})).starts_with("not found"));
        let (p, cfg) = (Fake::new("com.mybank.app"), settings(false, &[]));
        assert!(refused(&call_tool(&p, &cfg, "phone_wait", json!({}))).contains("protected_application_active"));
        assert_eq!(p.count(), 0);
    }

    #[test]
    fn allow_list_wins() {
        let (p, cfg) = (Fake::new("com.mybank.app"), settings(false, &["com.mybank.app"]));
        assert_eq!(call_tool(&p, &cfg, "phone_tap", json!({"x": 1, "y": 1}))["isError"], Value::Null);
    }

    #[test]
    fn read_only_mode() {
        let (p, cfg) = (Fake::new("com.android.settings"), settings(true, &[]));
        assert!(refused(&call_tool(&p, &cfg, "phone_tap", json!({"x": 1, "y": 1}))).contains("Read-only"));
        assert_eq!(call_tool(&p, &cfg, "phone_ui", json!({}))["isError"], Value::Null, "looking is still allowed");
    }

    #[test]
    fn kill_switch() {
        let (p, cfg) = (Fake::new("com.android.settings"), settings(false, &[]));
        std::fs::write(cfg.home.join("STOP"), "").unwrap();
        assert!(refused(&call_tool(&p, &cfg, "phone_screenshot", json!({}))).contains("Kill switch"));
        assert!(refused(&call_tool(&p, &cfg, "phone_key", json!({"key": "HOME"}))).contains("Kill switch"));
        assert_eq!(p.count(), 0);
    }

    #[test]
    fn rejects_bad_input_and_logs() {
        let (p, cfg) = (Fake::new("com.android.settings"), settings(false, &[]));
        assert!(refused(&call_tool(&p, &cfg, "phone_key", json!({"key": "HOME; rm -rf /"}))).contains("key must"));
        assert!(refused(&call_tool(&p, &cfg, "phone_open_app", json!({"package": "a b;c"}))).contains("package must"));
        assert!(refused(&call_tool(&p, &cfg, "phone_tap", json!({"x": "one"}))).contains("missing or invalid"));
        assert!(refused(&call_tool(&p, &cfg, "nope", json!({}))).contains("unknown tool"));
        assert_eq!(p.count(), 0);
        let log = std::fs::read_to_string(cfg.home.join("actions.log")).unwrap();
        assert!(log.contains("phone_key") && log.contains("REFUSED/FAILED"));
    }

    #[test]
    fn formats_dates() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(1700000000), "2023-11-14T22:13:20Z");
        assert_eq!(iso(1709164800), "2024-02-29T00:00:00Z");
    }
}
