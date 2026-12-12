//! Live video and instant control of one phone. Two ways in, one picture:
//!   USB: the scrcpy server on the phone (Apache-2.0, Genymobile), about 50 fps, touches on scrcpy's control channel.
//!   Direct: the Ferry phone app over the encrypted link (no cable, same Wi-Fi), H.264 from its screen sharing.
//! The H.264 is decoded inside Ferry (OpenH264, both ways in) and every picture lands in `Frames`.
//! The scrcpy path is pinned to server 1.25 (the protocol changes between versions).

use eframe::egui;
use ferry::{
    agents::AgentHub,
    link::{ty, Link},
    pairing::Ready,
};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpStream,
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use ferry::adb::output_within;

/// Where decoded pictures are dropped for the window to pick up.
pub type Frames = Arc<Mutex<Option<egui::ColorImage>>>;

const PORT: u16 = 27183;
const VERSION: &str = "1.25";
const REMOTE_JAR: &str = "/data/local/tmp/ferry-server.jar";

#[derive(Clone, Copy, PartialEq)]
pub enum Via {
    Usb,
    Direct,
}

#[derive(Clone, Copy)]
pub enum Button {
    Back,
    Home,
    Apps,
    VolumeUp,
    VolumeDown,
    Power,
    Wake,
}

impl Button {
    fn android_key(self) -> i32 {
        match self {
            Button::Home => 3,
            Button::Back => 4,
            Button::Apps => 187,
            Button::VolumeUp => 24,
            Button::VolumeDown => 25,
            Button::Power => 26,
            Button::Wake => 224,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Button::Home => "HOME",
            Button::Back => "BACK",
            Button::Apps => "APP_SWITCH",
            Button::VolumeUp => "VOLUME_UP",
            Button::VolumeDown => "VOLUME_DOWN",
            Button::Power => "POWER",
            Button::Wake => "WAKE",
        }
    }
}

/// Numbers for the connection line: "Direct · 24 ms · 60 fps".
#[derive(Default)]
pub struct Stats {
    pub fps: AtomicU32,
    /// Round trip to the phone app in ms (Direct only), 0 = not measured yet.
    rtt_ms: AtomicU32,
    /// Time from your last click to the next new picture, in ms, smoothed. 0 = no click yet.
    touch_ms: AtomicU32,
    touch_at: Mutex<Option<Instant>>,
    /// When the newest video bytes arrived, to time how long decoding takes.
    last_rx: Mutex<Option<Instant>>,
}

impl Stats {
    /// What you feel: click to picture if we have seen one, else the network round trip.
    pub fn latency_ms(&self) -> Option<u32> {
        match (self.touch_ms.load(Ordering::Relaxed), self.rtt_ms.load(Ordering::Relaxed)) {
            (0, 0) => None,
            (0, r) => Some(r),
            (t, _) => Some(t),
        }
    }

    fn arrived(&self) {
        *self.last_rx.lock().unwrap() = Some(Instant::now());
    }

    /// Milliseconds from the newest video bytes arriving to a decoded picture, for FERRY_STATS.
    fn decode_ms(&self) -> f32 {
        self.last_rx.lock().unwrap().map_or(0.0, |t| t.elapsed().as_secs_f32() * 1000.0)
    }

    fn picture(&self) {
        if let Some(t) = self.touch_at.lock().unwrap().take() {
            let ms = t.elapsed().as_millis() as u32;
            if ms > 400 {
                return; // the tap did not change the screen (or this is an unrelated later picture): not a delay, so do not count it
            }
            let old = self.touch_ms.load(Ordering::Relaxed);
            self.touch_ms.store(if old == 0 { ms.max(1) } else { (old * 3 + ms) / 4 }, Ordering::Relaxed);
        }
    }
}

pub struct Stream {
    pub via: Via,
    /// The cable's way of mirroring, running over Wi-Fi.
    wireless: bool,
    /// Video size (also the coordinate space for touches) and the phone's real screen size. Both change when it turns.
    dims: Arc<Mutex<((u16, u16), (u16, u16))>>,
    pub stats: Arc<Stats>,
    control: Option<Mutex<TcpStream>>,
    link: Option<Arc<Link>>,
    next_id: AtomicU64,
    /// When the last move was sent, to keep the rate sensible.
    last_move: Mutex<Instant>,
    children: Mutex<Vec<Child>>,
    alive: Arc<AtomicBool>,
}

/// Counts pictures for the connection line and hands each one to the window.
struct Counter {
    count: u32,
    since: Instant,
    decode_total: f32,
}

impl Counter {
    fn new() -> Counter {
        Counter { count: 0, since: Instant::now(), decode_total: 0.0 }
    }

    fn show(&mut self, frames: &Frames, stats: &Stats, ctx: &egui::Context, size: [usize; 2], rgba: &[u8]) {
        self.count += 1;
        self.decode_total += stats.decode_ms();
        stats.picture();
        if self.since.elapsed() >= Duration::from_secs(1) {
            stats.fps.store(self.count, Ordering::Relaxed);
            if ferry::guard::env_var("FERRY_STATS").is_some() {
                eprintln!("video: {} frames/s at {}x{}, decode and hand-over {:.1} ms", self.count, size[0], size[1], self.decode_total / self.count.max(1) as f32);
            }
            (self.count, self.since, self.decode_total) = (0, Instant::now(), 0.0);
        }
        *frames.lock().unwrap() = Some(egui::ColorImage::from_rgba_premultiplied(size, rgba));
        ctx.request_repaint();
    }
}

/// Decodes the phone app's video inside Ferry. Each message from the phone is one whole picture, so it shows the moment
/// it arrives: the ffmpeg program holds pictures back until later ones start (measured: two pictures), which on a still
/// screen makes the last change after a tap late. It follows a new video size (the phone turned) by itself.
struct LinkDecoder(std::sync::mpsc::SyncSender<Vec<u8>>);

impl LinkDecoder {
    fn start(frames: Frames, stats: Arc<Stats>, ctx: egui::Context) -> LinkDecoder {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(8);
        thread::spawn(move || {
            let mut dec = match openh264::decoder::Decoder::new() {
                Ok(d) => d,
                Err(e) => return eprintln!("could not start the video decoder: {e}"),
            };
            let (mut rgba, mut counter) = (Vec::new(), Counter::new());
            for picture in rx {
                // A picture that cannot be decoded (one after a dropped picture) is skipped; the next full picture repairs it.
                let Ok(Some(yuv)) = dec.decode(&picture) else { continue };
                use openh264::formats::YUVSource;
                let (w, h) = yuv.dimensions();
                rgba.resize(w * h * 4, 0);
                yuv.write_rgba8(&mut rgba);
                counter.show(&frames, &stats, &ctx, [w, h], &rgba);
            }
        });
        LinkDecoder(tx)
    }

    fn write_all(&mut self, picture: &[u8]) -> Result<(), ()> {
        self.0.send(picture.to_vec()).map_err(|_| ())
    }
}

/// One packet from the scrcpy 1.25 server with send_frame_meta=true: 8 bytes of time and flags (the top bit marks codec
/// settings), 4 bytes of length, then the packet. See ScreenEncoder.writeFrameMeta in scrcpy 1.25.
fn read_packet(r: &mut impl Read) -> std::io::Result<(bool, Vec<u8>)> {
    let mut head = [0u8; 12];
    r.read_exact(&mut head)?;
    let flags = u64::from_be_bytes(head[..8].try_into().unwrap());
    let len = u32::from_be_bytes(head[8..].try_into().unwrap()) as usize;
    if len > 16 << 20 {
        return Err(std::io::Error::other("a video packet over 16 MB: the stream is out of step"));
    }
    let mut packet = vec![0; len];
    r.read_exact(&mut packet)?;
    Ok((flags >> 63 == 1, packet))
}

fn find_jar() -> Result<String, String> {
    let mut candidates: Vec<PathBuf> = vec![];
    if let Some(p) = ferry::guard::env_var("FERRY_SCRCPY_SERVER") {
        candidates.push(p.into());
    }
    candidates.push("/usr/share/scrcpy/scrcpy-server".into());
    candidates.push("/usr/local/share/scrcpy/scrcpy-server".into());
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("scrcpy-server"));
        }
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| "scrcpy-server file not found. Install scrcpy 1.25, or set FERRY_SCRCPY_SERVER.".to_string())
}

pub(crate) fn adb(args: &[&str]) -> Result<(), String> {
    let out = output_within(adb_command().args(args), Duration::from_secs(30)).map_err(|e| format!("could not run adb ({e})"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// The phone adb talks to. With wireless debugging on there can be two entries for it, so every call names one.
static PHONE: Mutex<String> = Mutex::new(String::new());

pub(crate) fn adb_command() -> Command {
    let mut c = ferry::adb::adb();
    let serial = PHONE.lock().unwrap().clone();
    if !serial.is_empty() {
        c.args(["-s", &serial]);
    }
    c
}

/// From `adb devices`: a ready phone, the one on a cable before the one on Wi-Fi (its name is an address with a colon).
fn pick(listing: &str) -> Option<String> {
    let ready: Vec<&str> = listing.lines().skip(1).filter_map(|l| l.strip_suffix("\tdevice")).collect();
    ready.iter().find(|d| !d.contains(':')).or_else(|| ready.first()).map(|d| d.to_string())
}

/// True when adb sees a phone that is ready: plugged in, or on Wi-Fi with wireless debugging on.
pub fn usb_phone() -> bool {
    if ferry::guard::env_var("FERRY_NO_USB").is_some() {
        return false; // for testing the Direct path with the cable still plugged in
    }
    let listing = output_within(ferry::adb::adb().arg("devices"), Duration::from_secs(5)).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let found = pick(&listing);
    *PHONE.lock().unwrap() = found.clone().unwrap_or_default();
    found.is_some()
}

/// If you turned on the fast Wi-Fi mode (the file holds the phone's address), knock there. It stops working when the phone
/// restarts, until wireless debugging is switched on again over the cable.
/// ponytail: a fixed address; if the router gives the phone a new one, set it up again over the cable.
pub fn reach_wireless(home: &std::path::Path) {
    if let Ok(address) = std::fs::read_to_string(home.join("WIRELESS_ADB")) {
        let _ = output_within(ferry::adb::adb().args(["connect", address.trim()]), Duration::from_secs(4));
    }
}

/// Turns the fast Wi-Fi mode off: the phone stops listening and Ferry stops knocking.
pub fn wireless_off(home: &std::path::Path) -> Result<(), String> {
    if let Ok(address) = std::fs::read_to_string(home.join("WIRELESS_ADB")) {
        let _ = output_within(ferry::adb::adb().args(["connect", address.trim()]), Duration::from_secs(4));
        let out = output_within(ferry::adb::adb().args(["-s", address.trim(), "usb"]), Duration::from_secs(10)).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(home.join("WIRELESS_ADB"));
        if !out.status.success() {
            return Err("Ferry no longer uses it, but the phone did not answer: restart the phone to switch wireless debugging off.".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_cable_comes_before_wifi() {
        let both = "List of devices attached\n192.168.1.5:5555\tdevice\nabc123\tdevice\n";
        assert_eq!(super::pick(both).as_deref(), Some("abc123"));
        assert_eq!(super::pick("List of devices attached\n192.168.1.5:5555\tdevice\n").as_deref(), Some("192.168.1.5:5555"));
        assert_eq!(super::pick("List of devices attached\nabc123\toffline\n"), None);
    }
}

impl Stream {
    fn new(via: Via, size: (u16, u16), alive: Arc<AtomicBool>, stats: Arc<Stats>) -> Stream {
        Stream { via, wireless: false, dims: Arc::new(Mutex::new((size, size))), stats, control: None, link: None, next_id: AtomicU64::new(1), last_move: Mutex::new(Instant::now()), children: Mutex::new(vec![]), alive }
    }

    /// USB: starts the scrcpy server on the phone and the decoder here.
    pub fn start_usb(frames: Frames, ctx: egui::Context) -> Result<Arc<Stream>, String> {
        let jar = find_jar()?;
        adb(&["push", &jar, REMOTE_JAR])?;
        let _ = adb(&["shell", "pkill -f com.genymobile.scrcpy.Server"]); // a leftover from an earlier run
        adb(&["forward", &format!("tcp:{PORT}"), "localabstract:scrcpy"])?;

        let server = adb_command()
            .args(["shell", &format!(
                "CLASSPATH={REMOTE_JAR} app_process / com.genymobile.scrcpy.Server {VERSION} log_level=warn max_size=1280 \
                 bit_rate=8000000 max_fps=60 tunnel_forward=true send_frame_meta=true control=true \
                 clipboard_autosync=false cleanup=false"
            )])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;

        // The server needs a moment to start listening. adb accepts our connection at once, so the real
        // sign of readiness is the one "dummy byte" the server sends. After it the server waits for the
        // second (control) connection, and only then sends the device name and screen size.
        let started = Instant::now();
        let (mut video, control) = loop {
            if let Ok(mut v) = TcpStream::connect(("127.0.0.1", PORT)) {
                let _ = v.set_read_timeout(Some(Duration::from_secs(2)));
                let mut dummy = [0u8; 1];
                if v.read_exact(&mut dummy).is_ok() {
                    if let Ok(c) = TcpStream::connect(("127.0.0.1", PORT)) {
                        let _ = c.set_nodelay(true);
                        break (v, c);
                    }
                }
            }
            if started.elapsed() > Duration::from_secs(12) {
                return Err("the phone did not answer. Is USB debugging on and the screen unlocked?".into());
            }
            thread::sleep(Duration::from_millis(150));
        };
        let mut meta = [0u8; 68]; // 64 bytes device name, then width and height (u16 each)
        video.read_exact(&mut meta).map_err(|e| format!("the phone sent no screen size ({e})"))?;
        let _ = video.set_read_timeout(None);
        let (w, h) = (u16::from_be_bytes([meta[64], meta[65]]), u16::from_be_bytes([meta[66], meta[67]]));

        // The server also talks on the control channel (clipboard). Read and ignore it so it never blocks.
        if let Ok(mut drain) = control.try_clone() {
            thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while drain.read(&mut buf).map_or(false, |n| n > 0) {}
            });
        }

        let (alive, stats) = (Arc::new(AtomicBool::new(true)), Arc::new(Stats::default()));
        let mut to_decoder = LinkDecoder::start(frames, stats.clone(), ctx);
        let (reader_stats, reader_alive) = (stats.clone(), alive.clone());
        thread::spawn(move || {
            // The codec settings (SPS/PPS) come as their own packet; they go in front of the next picture.
            let mut config = Vec::new();
            while let Ok((is_config, packet)) = read_packet(&mut video) {
                if is_config {
                    config = packet;
                    continue;
                }
                reader_stats.arrived();
                let picture = if config.is_empty() { packet } else { [std::mem::take(&mut config), packet].concat() };
                if to_decoder.write_all(&picture).is_err() {
                    break;
                }
            }
            reader_alive.store(false, Ordering::Relaxed);
        });
        let mut s = Stream::new(Via::Usb, (w, h), alive, stats);
        s.wireless = PHONE.lock().unwrap().contains(':');
        s.control = Some(Mutex::new(control));
        s.children = Mutex::new(vec![server]);
        Ok(Arc::new(s))
    }

    /// Direct: video from the Ferry phone app over the encrypted link. The phone must be sharing its screen.
    pub fn start_link(ready: Ready, frames: Frames, ctx: egui::Context, agents: AgentHub) -> Result<Arc<Stream>, String> {
        let (link, phone) = (ready.link, ready.phone);
        link.set_recv_timeout(Some(Duration::from_secs(20))); // we ping every second, so 20 s of silence means the phone is gone
        let (alive, stats) = (Arc::new(AtomicBool::new(true)), Arc::new(Stats::default()));
        let t0 = Instant::now();
        let (ping_link, ping_alive) = (link.clone(), alive.clone());
        thread::spawn(move || {
            while ping_alive.load(Ordering::Relaxed) {
                if ping_link.send(ty::PING, &(t0.elapsed().as_micros() as u64).to_be_bytes()).is_err() {
                    break;
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
        // Agents need only the phone app, not the picture, so they get the link at once, while screen sharing is still unconfirmed.
        agents.set_link(Some(link.clone()), &phone);
        let give_up = |why: &str| {
            alive.store(false, Ordering::Relaxed);
            agents.set_link(None, "");
            link.close();
            Err(why.to_string())
        };
        let mut looked_for_usb = Instant::now();
        // ponytail: this holds the connection loop until sharing starts, so a second phone waits its turn.
        let info: Value = loop {
            match link.recv() {
                Ok((ty::VIDEO_INFO, body)) => match serde_json::from_slice(&body) {
                    Ok(v) => break v,
                    Err(_) => return give_up("The phone sent a video size that makes no sense."),
                },
                Ok((ty::REPLY, body)) => agents.on_reply(&body),
                Ok((ty::EVENT, body)) => agents.on_event(&body),
                Ok((t @ (ty::FILE | ty::FILE_DATA | ty::CLIP), body)) => {
                    agents.files().on_frame(t, &body);
                }
                Ok((ty::BYE, _)) | Err(_) => return give_up("Lost the phone before it shared its screen."),
                Ok(_) => {}
            }
            if looked_for_usb.elapsed() >= Duration::from_secs(5) {
                looked_for_usb = Instant::now();
                if usb_phone() {
                    return give_up(""); // a cable was plugged in: show its picture instead
                }
            }
        };
        let n = |k: &str| info[k].as_u64().unwrap_or(0) as u16;
        let (w, h, screen) = (n("vw"), n("vh"), (n("sw"), n("sh")));
        if w == 0 || h == 0 || screen.0 == 0 || screen.1 == 0 {
            return give_up("The phone sent a video size that makes no sense.");
        }

        let dims = Arc::new(Mutex::new(((w, h), screen)));
        // The reader below notices a dead link; a decoder that ends (also one replaced after a turn) must not end the stream.
        let dims2 = dims.clone();
        let mut to_decoder = LinkDecoder::start(frames, stats.clone(), ctx);
        agents.set_screen(screen.0, screen.1);
        let reader_agents = agents.clone();
        let (reader_link, reader_stats, reader_alive) = (link.clone(), stats.clone(), alive.clone());
        thread::spawn(move || {
            // The phone's sound goes to `pacat`, the sound player that comes with PulseAudio and PipeWire, started on the first sound.
            let mut player: Option<(Child, ChildStdin)> = None;
            loop {
                match reader_link.recv() {
                    Ok((ty::VIDEO_INFO, body)) => {
                        let Ok(v) = serde_json::from_slice::<Value>(&body) else { continue };
                        let n = |k: &str| v[k].as_u64().unwrap_or(0) as u16;
                        let (size, screen) = ((n("vw"), n("vh")), (n("sw"), n("sh")));
                        if size.0 == 0 || size.1 == 0 || screen.0 == 0 || screen.1 == 0 || *dims2.lock().unwrap() == (size, screen) {
                            continue;
                        }
                        *dims2.lock().unwrap() = (size, screen); // the decoder follows the new size by itself
                        reader_agents.set_screen(screen.0, screen.1);
                    }
                    Ok((ty::AUDIO, body)) => {
                        if player.is_none() {
                            player = Command::new("pacat")
                                .args(["--playback", "--rate=48000", "--format=s16le", "--channels=2", "--latency-msec=50", "--client-name=Ferry", "--stream-name=Phone"])
                                .stdin(Stdio::piped())
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .spawn()
                                .ok()
                                .and_then(|mut c| c.stdin.take().map(|i| (c, i)));
                        }
                        if player.as_mut().is_some_and(|(_, stdin)| stdin.write_all(&body).is_err()) {
                            player = None; // the player closed; the picture carries on without sound
                        }
                    }
                    Ok((ty::VIDEO, body)) => {
                        reader_stats.arrived();
                        if to_decoder.write_all(&body).is_err() {
                            break;
                        }
                    }
                    Ok((ty::PONG, body)) => {
                        if let Ok(b) = body.try_into() {
                            let sent = u64::from_be_bytes(b);
                            reader_stats.rtt_ms.store((t0.elapsed().as_micros() as u64).saturating_sub(sent) as u32 / 1000 + 1, Ordering::Relaxed);
                        }
                    }
                    Ok((ty::REPLY, body)) => reader_agents.on_reply(&body),
                    Ok((ty::EVENT, body)) => reader_agents.on_event(&body),
                    Ok((t @ (ty::FILE | ty::FILE_DATA | ty::CLIP), body)) => {
                        reader_agents.files().on_frame(t, &body);
                    }
                    Ok((ty::BYE, _)) => {
                        reader_agents.lost("the phone said goodbye (disconnected there)".into());
                        break;
                    }
                    Err(e) => {
                        reader_agents.lost(format!("no word from the phone ({e})"));
                        break;
                    }
                    Ok(_) => {}
                }
            }
            if let Some((mut child, _)) = player {
                let _ = child.kill();
            }
            reader_agents.set_link(None, "");
            reader_alive.store(false, Ordering::Relaxed);
            reader_link.close();
        });
        let mut s = Stream::new(Via::Direct, (w, h), alive, stats);
        s.link = Some(link);
        s.dims = dims;
        Ok(Arc::new(s))
    }

    /// The phone's real screen size in pixels (what agents' coordinates use). The video may be smaller.
    pub fn screen_size(&self) -> (u16, u16) {
        let (size, screen) = *self.dims.lock().unwrap();
        if self.link.is_some() { screen } else { size }
    }

    /// How you are connected, in words.
    pub fn way(&self) -> &'static str {
        match (self.via, self.wireless) {
            (Via::Usb, false) => "USB cable",
            (Via::Usb, true) => "Wi-Fi, fast",
            (Via::Direct, _) => "Same Wi-Fi",
        }
    }

    pub fn size(&self) -> (u16, u16) {
        self.dims.lock().unwrap().0
    }

    /// Ends this connection now (the Disconnect button).
    pub fn close(&self) {
        self.alive.store(false, Ordering::Relaxed);
        if let Some(l) = &self.link {
            l.close();
        }
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    /// Blocks until the video stops (phone unplugged, screen locked for long, Wi-Fi lost).
    pub fn wait_ended(&self) {
        while self.is_alive() {
            thread::sleep(Duration::from_millis(200));
        }
    }

    fn send_control(&self, msg: &[u8]) {
        if ferry::computer::busy() {
            return; // an agent's click on the phone view is not you
        }
        if let Some(c) = &self.control {
            let _ = c.lock().unwrap().write_all(msg);
        }
    }

    /// A command to the phone app. "who":"you" tells the phone that a person is at the keyboard, not an agent.
    fn command(&self, mut v: Value) {
        if ferry::computer::busy() {
            return;
        }
        if let Some(link) = &self.link {
            v["id"] = json!(self.next_id.fetch_add(1, Ordering::Relaxed));
            v["who"] = json!("you");
            let link = link.clone();
            thread::spawn(move || {
                let _ = link.send(ty::CMD, v.to_string().as_bytes());
            });
        }
    }

    /// Sends a command at once, on this thread, so touches arrive in the order they happened (a thread per touch could reorder them).
    fn command_now(&self, mut v: Value) {
        if ferry::computer::busy() {
            return;
        }
        if let Some(link) = &self.link {
            v["who"] = json!("you");
            let _ = link.send(ty::CMD, v.to_string().as_bytes());
        }
    }

    /// action: 0 = finger down, 1 = up, 2 = move. x and y are in video pixels.
    pub fn touch(&self, action: u8, x: i32, y: i32) {
        let (w, h) = self.size();
        if action == 0 {
            *self.stats.touch_at.lock().unwrap() = Some(Instant::now());
        }
        if self.link.is_some() {
            // Live touch: the phone gets finger down, move and up as they happen, like a real finger.
            let (sw, sh) = self.screen_size();
            let scale = |v: i32, from: u16, to: u16| v.clamp(0, from as i32 - 1) as i64 * to as i64 / from as i64;
            let (px, py) = (scale(x, w, sw), scale(y, h, sh));
            let op = ["down", "up", "move"][action as usize];
            if action == 2 {
                // At most one move every 12 ms: the phone can only draw about that fast, and newer positions replace older ones.
                let mut last = self.last_move.lock().unwrap();
                if last.elapsed() < Duration::from_millis(12) {
                    return;
                }
                *last = Instant::now();
            }
            self.command_now(json!({"op": op, "x": px, "y": py}));
            return;
        }
        let mut m = vec![2, action];
        m.extend(u64::MAX.to_be_bytes()); // pointer id: the mouse
        m.extend((x.clamp(0, w as i32 - 1) as u32).to_be_bytes());
        m.extend((y.clamp(0, h as i32 - 1) as u32).to_be_bytes());
        m.extend(w.to_be_bytes());
        m.extend(h.to_be_bytes());
        m.extend((if action == 1 { 0u16 } else { 0xffff }).to_be_bytes()); // pressure
        m.extend((if action == 1 { 0u32 } else { 1 }).to_be_bytes()); // buttons: primary
        self.send_control(&m);
    }

    /// Mouse wheel: `dy` > 0 scrolls the content down (finger moves up).
    pub fn scroll(&self, x: i32, y: i32, dy: f32) {
        let (w, h) = self.size();
        if self.link.is_some() {
            let (sw, sh) = self.screen_size();
            let (px, py) = (x.clamp(0, w as i32 - 1) as i64 * sw as i64 / w as i64, y.clamp(0, h as i32 - 1) as i64 * sh as i64 / h as i64);
            let run = (sh as f32 * 0.25 * dy.signum()) as i64;
            let to = (py - run).clamp(0, sh as i64 - 1);
            self.command(json!({"op": "swipe", "x1": px, "y1": py, "x2": px, "y2": to, "ms": 180}));
            return;
        }
        let mut m = vec![3];
        m.extend((x.clamp(0, w as i32 - 1) as u32).to_be_bytes());
        m.extend((y.clamp(0, h as i32 - 1) as u32).to_be_bytes());
        m.extend(w.to_be_bytes());
        m.extend(h.to_be_bytes());
        m.extend(0i32.to_be_bytes()); // horizontal
        m.extend((if dy > 0.0 { -1i32 } else { 1 }).to_be_bytes()); // vertical
        self.send_control(&m);
    }

    /// Press and release one of the phone's buttons.
    pub fn press(&self, b: Button) {
        if self.link.is_some() {
            self.command(json!({"op": "key", "key": b.name()}));
            return;
        }
        for action in [0u8, 1] {
            let mut m = vec![0, action];
            m.extend(b.android_key().to_be_bytes());
            m.extend(0i32.to_be_bytes()); // repeat
            m.extend(0i32.to_be_bytes()); // meta state
            self.send_control(&m);
        }
    }

    /// Types the text into the focused field, so any language works.
    pub fn text(&self, text: &str) {
        if self.link.is_some() {
            // On this thread: a thread per key could deliver them out of order, which ruins a password.
            self.command_now(json!({"op": "type", "text": text, "id": self.next_id.fetch_add(1, Ordering::Relaxed)}));
            return;
        }
        if text.is_ascii() {
            let mut m = vec![1]; // inject text: typed like a keyboard, the clipboard is left alone
            m.extend((text.len() as u32).to_be_bytes());
            m.extend(text.as_bytes());
            self.send_control(&m);
            return;
        }
        let mut m = vec![9, 1]; // set clipboard, and paste (any language)
        m.extend((text.len() as u32).to_be_bytes());
        m.extend(text.as_bytes());
        self.send_control(&m);
    }

    /// Is this the cable stream (no Ferry link carrying it)?
    pub fn usb(&self) -> bool {
        self.link.is_none()
    }

    /// Editing keys from your keyboard: "backspace", "delete", "left", "right", "enter".
    pub fn edit(&self, action: &str) {
        if self.link.is_some() {
            self.command_now(json!({"op": "edit", "action": action}));
            return;
        }
        let code: i32 = match action {
            "backspace" => 67,
            "delete" => 112,
            "left" => 21,
            "right" => 22,
            "enter" | "newline" => 66,
            _ => return,
        };
        for down in [0u8, 1] {
            let mut m = vec![0, down];
            m.extend(code.to_be_bytes());
            m.extend(0i32.to_be_bytes());
            m.extend(0i32.to_be_bytes());
            self.send_control(&m);
        }
    }

    /// Switches between sideways and upright (USB only), then restarts the stream so the picture has the new shape.
    /// Upright again puts auto-rotate back the way it was before, so the phone is never left locked or upside down.
    pub fn rotate(&self) -> Result<(), String> {
        if self.via != Via::Usb {
            return Err("Rotate works with the USB cable for now (plug in and Ferry switches to USB by itself).".into());
        }
        // Going sideways saves the auto-rotate switch on the phone; coming back puts that saved value back (off if none).
        adb(&["shell", "f=/data/local/tmp/ferry_autorotate; if [ \"$(settings get system user_rotation)\" = 0 ]; then settings get system accelerometer_rotation > $f; settings put system accelerometer_rotation 0; settings put system user_rotation 1; else settings put system user_rotation 0; settings put system accelerometer_rotation $(cat $f 2>/dev/null || echo 0); fi"])?;
        self.alive.store(false, Ordering::Relaxed);
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        for c in self.children.lock().unwrap().iter_mut() {
            let _ = c.kill();
        }
        if let Some(l) = &self.link {
            let _ = l.send(ty::BYE, b"");
            l.close();
        }
        if self.control.is_some() {
            let _ = adb(&["forward", "--remove", &format!("tcp:{PORT}")]);
            let _ = adb(&["shell", "pkill -f com.genymobile.scrcpy.Server"]);
        }
    }
}

#[cfg(test)]
mod decoder_tests {
    /// Packets from the scrcpy server come apart at the right places, codec settings marked as such.
    #[test]
    fn scrcpy_packets_come_apart() {
        let mut wire = vec![];
        for (flags, body) in [(1u64 << 63, &b"sps"[..]), (1u64 << 62 | 5, &b"picture one"[..]), (6, &b""[..])] {
            wire.extend(flags.to_be_bytes());
            wire.extend((body.len() as u32).to_be_bytes());
            wire.extend(body);
        }
        let mut r = &wire[..];
        assert_eq!(super::read_packet(&mut r).unwrap(), (true, b"sps".to_vec()));
        assert_eq!(super::read_packet(&mut r).unwrap(), (false, b"picture one".to_vec()));
        assert_eq!(super::read_packet(&mut r).unwrap(), (false, vec![]));
        assert!(super::read_packet(&mut r).is_err(), "the end of the stream ends reading");
    }

    /// Every whole picture fed in comes out at once, none held back (the ffmpeg program held two), which is why the USB
    /// path decodes inside Ferry too. Needs ffmpeg to make a test video; skipped without it.
    #[test]
    fn each_picture_comes_out_at_once() {
        let Ok(out) = std::process::Command::new("ffmpeg")
            .args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=720x1600:rate=30", "-t", "0.5", "-pix_fmt", "yuv420p", "-c:v", "libx264", "-bf", "0", "-f", "h264", "pipe:1"])
            .output()
        else {
            return;
        };
        let data = out.stdout;
        // Cut before every slice that starts a new picture (first_mb_in_slice = 0); SPS/PPS stay with the first picture.
        let mut cuts = vec![0];
        for i in 4..data.len().saturating_sub(2) {
            if data[i - 3..i] == [0, 0, 1] && matches!(data[i] & 0x1f, 1 | 5) && data[i + 1] & 0x80 != 0 {
                let start = if i >= 4 && data[i - 4] == 0 { i - 4 } else { i - 3 };
                if start > 0 {
                    cuts.push(start);
                }
            }
        }
        cuts.push(data.len());
        let mut dec = openh264::decoder::Decoder::new().unwrap();
        let pictures: Vec<&[u8]> = cuts.windows(2).map(|w| &data[w[0]..w[1]]).collect();
        assert!(pictures.len() >= 10, "only {} pictures", pictures.len());
        for (n, p) in pictures.iter().enumerate() {
            let has_picture = p.windows(4).any(|w| w[..3] == [0, 0, 1] && matches!(w[3] & 0x1f, 1 | 5));
            assert_eq!(dec.decode(p).unwrap().is_some(), has_picture, "part {n} (a picture: {has_picture})");
        }
    }
}
