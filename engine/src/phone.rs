//! What a phone backend must do: the Ferry app over the encrypted link (`agents::Remote`), or adb (`adb::Adb`).

pub type Res = Result<String, String>;

pub trait Phone {
    fn devices(&self) -> Res;
    fn connect(&self, host: &str) -> Res;
    /// A picture: PNG or JPEG bytes.
    fn screenshot(&self) -> Result<Vec<u8>, String>;
    /// Text list of what is on screen, with tap coordinates.
    fn ui(&self) -> Res;
    /// Fast tapping of one point that runs on the phone itself, with an end time. Only the Ferry app can do it.
    fn repeat_tap(&self, _args: &serde_json::Value) -> Res {
        Err("Repeat tapping needs the Ferry app on the phone.".into())
    }
    fn repeat_stop(&self) -> Res {
        Err("Repeat tapping needs the Ferry app on the phone.".into())
    }
    /// How long since the person last touched the phone, and how repeat tapping is doing. Only the Ferry app can say.
    fn idle(&self) -> Res {
        Err("Only the Ferry app on the phone can tell how long since you touched it.".into())
    }
    /// Texts and calls (phone_messages, phone_send_message, phone_calls, phone_call, phone_answer_call, phone_hang_up).
    /// Only the Ferry app can do them, under the phone's own rules.
    fn talk(&self, _tool: &str, _args: &serde_json::Value) -> Res {
        Err("Texts and calls need the Ferry app on the phone, linked.".into())
    }
    /// This computer's screen, mouse and keyboard (the computer_ tools). Only through the Ferry app on this computer.
    fn computer(&self, _tool: &str, _args: &serde_json::Value) -> Result<serde_json::Value, String> {
        Err("The computer tools need the Ferry app running on this computer.".into())
    }
    /// The agent just introduced itself: say so to whoever lists connected agents.
    fn hello(&self) {}
    /// The phone waiting by itself for the screen to settle or `text` to show. None: it cannot, so poll `ui` instead.
    fn wait(&self, _text: &str, _timeout_ms: u64) -> Option<Res> {
        None
    }
    fn tap(&self, x: i64, y: i64) -> Res;
    fn swipe(&self, x1: i64, y1: i64, x2: i64, y2: i64, ms: i64) -> Res;
    /// A swipe that goes nowhere is a long press, on every backend.
    fn long_press(&self, x: i64, y: i64, ms: i64) -> Res {
        self.swipe(x, y, x, y, ms)
    }
    fn drag(&self, x1: i64, y1: i64, x2: i64, y2: i64, ms: i64) -> Res;
    fn type_text(&self, text: &str) -> Res;
    fn key(&self, key: &str) -> Res;
    fn open_app(&self, package: &str) -> Res;
    /// Package name of the app on screen ("" if unknown).
    fn foreground(&self) -> Res;
    /// True when the other end decides for itself which apps are protected, from your choices there. Then the computer's
    /// app-name guess stays out of the way. False unless a backend can promise that.
    fn guards_itself(&self) -> bool {
        false
    }
}

/// Stands in when there is no encrypted link: every call says why, and nothing touches a phone.
pub struct NoLink;

/// Why there is no link, as last said by the Ferry link on this computer (see `Remote::go`).
static HINT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn set_hint(text: &str) {
    *HINT.lock().unwrap() = text.to_string();
}

fn no_link() -> String {
    let hint = HINT.lock().unwrap().clone();
    let why = if hint.is_empty() { "Ferry could not start its link on this computer (see daemon.log in the Ferry folder).".to_string() } else { hint };
    format!("No phone is linked. {why} (Ferry never switches to adb by itself, because that would skip the phone's rules.)")
}

impl Phone for NoLink {
    fn devices(&self) -> Res { Err(no_link()) }
    fn connect(&self, _: &str) -> Res { Err(no_link()) }
    fn screenshot(&self) -> Result<Vec<u8>, String> { Err(no_link()) }
    fn ui(&self) -> Res { Err(no_link()) }
    fn tap(&self, _: i64, _: i64) -> Res { Err(no_link()) }
    fn swipe(&self, _: i64, _: i64, _: i64, _: i64, _: i64) -> Res { Err(no_link()) }
    fn drag(&self, _: i64, _: i64, _: i64, _: i64, _: i64) -> Res { Err(no_link()) }
    fn type_text(&self, _: &str) -> Res { Err(no_link()) }
    fn key(&self, _: &str) -> Res { Err(no_link()) }
    fn open_app(&self, _: &str) -> Res { Err(no_link()) }
    fn foreground(&self) -> Res { Err(no_link()) }
    fn guards_itself(&self) -> bool { true } // it does nothing at all
}
