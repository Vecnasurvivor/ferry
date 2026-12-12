#![cfg_attr(windows, windows_subsystem = "windows")] // no console window behind the app
//! Ferry desktop: see your phone, control it with your mouse and keyboard, with or without a cable.
//! Left: your phone and its notifications. Right: Photos, Files, Agents, Activity. The phone's screen opens full width.
//! USB is used when adb sees the phone, otherwise the Ferry phone app over the encrypted link.

mod access;
mod agent_ui;
mod devices;
mod files_ui;
mod home;
mod icons;
mod notes;
mod pair;
mod phone_panel;
mod photos;
mod record;
mod stream;
mod talk;
mod theme;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke};
use ferry::{agents::{log_activity, AgentHub}, guard::home_dir, pairing::Hub};
use icons::Icon;
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use stream::{Button, Frames, Stream, Via};
use theme::{BLUE, GREEN, ink, ink2, ink3, RED};

type Shared<T> = Arc<Mutex<T>>;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Devices,
    Device(ferry::link::KeyId),
    Pair,
    Phone,
    Photos,
    Messages,
    Calls,
    Settings,
    Files,
    Activity,
    Permissions,
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Control,
    Agent,
}

struct Ferry {
    home: PathBuf,
    hub: Option<Hub>,
    /// Agents (Claude Code, Codex) come in through here; it holds the link to the phone for them.
    agents: AgentHub,
    page: Page,
    tab: Tab,
    pairing: pair::PairView,
    /// Whether a phone was connected last frame, to notice the moment one connects.
    was_live: bool,
    /// "Forget this phone" was pressed once and waits for the second press.
    confirm_forget: bool,
    /// A button asked for the file chooser; it opens on the next frame, where the window is known.
    pick_files: bool,
    access: access::AccessView,
    fullscreen: bool,
    /// For testing: FERRY_FULLSCREEN=1 goes full screen as soon as a phone is live.
    fullscreen_when_live: bool,
    fullscreen_applied: bool,
    frames: Frames,
    texture: Option<egui::TextureHandle>,
    logo: egui::TextureHandle,
    stream: Shared<Option<Arc<Stream>>>,
    notice: Shared<String>,
    phone_name: Shared<String>,
    /// A stream existed and then stopped: show the "stream ended" state with a Reconnect button.
    ended: Arc<AtomicBool>,
    retry: Arc<AtomicBool>,
    started: bool,
    touching: bool,
    last_touch: (i32, i32),
    last_scroll: Instant,
    marks: Vec<(egui::Pos2, Instant)>,
    typed: String,
    want_shot: bool,
    /// You asked for the phone's screen and its picture has not arrived yet.
    want_view: Option<Instant>,
    /// The phone was asked for pictures; it is told to stop when you leave its screen.
    watching: bool,
    paused: bool,
    readonly: bool,
    allow: String,
    log: Vec<String>,
    last_log: Instant,
    /// When you last flipped a switch that the phone also reports, so a stale report does not flip it back.
    toggled_at: Instant,
    photos: photos::Photos,
    talk: talk::Talk,
    notes: notes::NotesView,
    /// How many phone notifications have been announced.
    noted: u64,
    /// Approvals already announced outside the window, so each is announced once.
    announced: Vec<u64>,
    /// Clipboard and files (the engine does the work; `files_view` is the page).
    files: ferry::transfer::Files,
    files_view: files_ui::FilesView,
    /// Control is in its own window.
    popped: bool,
    /// A short message about a clipboard or file action, shown for a few seconds.
    toast: Option<(Instant, String)>,
    /// For testing without a mouse: FERRY_TEST_SEND=/folder sends every file in it, and FERRY_TEST_CLIP=text sends that text, once a phone is linked.
    test_done: bool,
    /// A lesson being recorded (the Record button), and one just finished that waits for a name.
    recording: Option<record::Recording>,
    naming: Option<Naming>,
}

struct Naming {
    video: PathBuf,
    seconds: u64,
    name: String,
    about: String,
}

/// Keeps the phone connected: USB if adb sees it, else a phone that paired over Wi-Fi. When the video ends, tries again.
fn keep_connected(home: PathBuf, ctx: egui::Context, frames: Frames, slot: Shared<Option<Arc<Stream>>>, notice: Shared<String>, name: Shared<String>, ended: Arc<AtomicBool>, retry: Arc<AtomicBool>, hub: Option<Hub>, agents: AgentHub) {
    std::thread::spawn(move || loop {
        // "Disconnect" in the window: no new connection, from the cable or from the phone, until Connect is pressed.
        if home.join(ferry::agents::DISCONNECTED).exists() {
            if let Some(ready) = hub.as_ref().and_then(|h| h.take_ready()) {
                ready.link.close();
            }
            agents.set_hint(ferry::agents::DISCONNECTED_HINT.into());
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        if !stream::usb_phone() {
            stream::reach_wireless(&home);
        }
        let attempt = if stream::usb_phone() {
            *name.lock().unwrap() = "Phone (USB)".into();
            Some(Stream::start_usb(frames.clone(), ctx.clone()))
        } else if let Some(ready) = hub.as_ref().and_then(|h| h.take_ready()) {
            *name.lock().unwrap() = ready.phone.clone();
            *notice.lock().unwrap() = format!("{} is connected. Click Open screen to see it.", ready.phone);
            ctx.request_repaint();
            Some(Stream::start_link(ready, frames.clone(), ctx.clone(), agents.clone()))
        } else {
            if let Some(h) = &hub {
                agents.set_hint(h.link_hint());
                h.try_known(); // quietly dial phones we have paired before (this works past the firewall)
            }
            None
        };
        match attempt {
            Some(Ok(s)) => {
                if s.via == Via::Usb {
                    if let Some(h) = hub.clone() {
                        keep_agent_link(s.clone(), h, agents.clone()); // agents still go over the encrypted link, not adb
                    }
                }
                *notice.lock().unwrap() = String::new();
                ended.store(false, Ordering::Relaxed);
                *slot.lock().unwrap() = Some(s.clone());
                log_activity(&home, &format!("{} connected · {}", name.lock().unwrap(), s.way()));
                ctx.request_repaint();
                s.wait_ended();
                *slot.lock().unwrap() = None;
                ended.store(true, Ordering::Relaxed);
                log_activity(&home, &format!("{} disconnected", name.lock().unwrap()));
            }
            Some(Err(e)) => *notice.lock().unwrap() = e,
            None => {}
        }
        ctx.request_repaint();
        for _ in 0..15 {
            if retry.swap(false, Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
}

/// While the picture comes over USB, still hold the encrypted link to the phone app (over Wi-Fi) for agents, so the
/// phone's rules and approvals apply to them. Stops when the USB picture stops.
fn keep_agent_link(stream: Arc<Stream>, hub: Hub, agents: AgentHub) {
    std::thread::spawn(move || {
        while stream.is_alive() {
            if !agents.snapshot().phone_linked {
                hub.try_known();
                if let Some(ready) = hub.take_ready() {
                    let a = agents.clone();
                    std::thread::spawn(move || a.serve_link(ready));
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        agents.close_link();
    });
}

fn ago(secs: u64) -> String {
    match ferry::now_secs().saturating_sub(secs) {
        0..=59 => "just now".to_string(),
        s @ 60..=3599 => format!("{} min ago", s / 60),
        s @ 3600..=86399 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86400),
    }
}

fn png_image(bytes: &[u8]) -> egui::ColorImage {
    let rgba = image::load_from_memory(bytes).expect("a bundled image").to_rgba8();
    egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw())
}

impl Ferry {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let home = home_dir();
        theme::install(&cc.egui_ctx, home.join("DARK").exists());
        ferry::agents::stop_daemon(&home); // a windowless link may be holding the phone: this window takes over
        let hub = match Hub::start(home.clone(), ferry::pairing::computer_name()) {
            Ok(h) => {
                h.start_anywhere();
                Some(h)
            }
            Err(e) => {
                eprintln!("could not listen for phones: {e}");
                None
            }
        };
        let agents = AgentHub::start(home.clone()).expect("Ferry needs a local port for agents");
        // Written so a gap in the log is explained: a killed or restarted app cannot say that the link ended.
        log_activity(&home, "Ferry started");
        Ferry {
            hub: hub.clone(),
            files: agents.files(),
            files_view: files_ui::FilesView::new(),
            popped: false,
            toast: None,
            test_done: false,
            recording: None,
            naming: None,
            agents,
            // For testing without a mouse: FERRY_PAGE=devices or device opens on that page.
            page: match ferry::guard::env_var("FERRY_PAGE").as_deref() {
                Some("photos") => Page::Photos,
                Some("messages") => Page::Messages,
                Some("calls") => Page::Calls,
                Some("devices") => Page::Devices,
                Some("access") => Page::Permissions,
                Some("clipboard") => Page::Files,
                Some("settings") => Page::Settings,
                Some("pair") => Page::Pair,
                Some("activity") => Page::Activity,
                Some("device") => hub.as_ref().and_then(|h| h.paired().first().map(|p| Page::Device(p.id))).unwrap_or(Page::Devices),
                Some("files") => Page::Files,
                _ => Page::Photos,
            },
            tab: Tab::Control,
            pairing: pair::PairView::new(),
            was_live: false,
            confirm_forget: false,
            pick_files: false,
            access: Default::default(),
            fullscreen: false,
            fullscreen_when_live: ferry::guard::env_var("FERRY_FULLSCREEN").is_some(),
            fullscreen_applied: false,
            frames: Arc::new(Mutex::new(None)),
            texture: None,
            logo: cc.egui_ctx.load_texture("logo", png_image(include_bytes!("../assets/logo-tile-64.png")), egui::TextureOptions::LINEAR),
            stream: Arc::new(Mutex::new(None)),
            notice: Arc::new(Mutex::new(String::new())),
            phone_name: Arc::new(Mutex::new(String::new())),
            ended: Arc::new(AtomicBool::new(false)),
            retry: Arc::new(AtomicBool::new(false)),
            started: false,
            touching: false,
            last_touch: (-1, -1),
            last_scroll: Instant::now(),
            marks: vec![],
            typed: String::new(),
            want_shot: false,
            want_view: None,
            watching: false,
            paused: home.join("STOP").exists(),
            readonly: home.join("READONLY").exists(),
            allow: fs::read_to_string(home.join("allow.txt")).unwrap_or_default().replace('\n', ", "),
            log: vec![],
            last_log: Instant::now() - Duration::from_secs(10),
            toggled_at: Instant::now() - Duration::from_secs(10),
            announced: vec![],
            photos: Default::default(),
            talk: Default::default(),
            notes: Default::default(),
            noted: 0,
            home,
        }
    }

    fn live(&self) -> Option<Arc<Stream>> {
        self.stream.lock().unwrap().clone()
    }

    fn set_flag(&self, name: &str, on: bool) {
        let path = self.home.join(name);
        if on {
            let _ = fs::write(path, "");
        } else {
            let _ = fs::remove_file(path);
        }
    }

    fn say(&self, text: impl Into<String>) {
        *self.notice.lock().unwrap() = text.into();
    }

    /// Saves a picture to ~/Pictures/Ferry.
    fn save_screenshot(&self, img: &egui::ColorImage) {
        let dir = ferry::user_home().join("Pictures").join("Ferry");
        let _ = fs::create_dir_all(&dir);
        let path = dir.join(format!("ferry-{}.png", ferry::now_secs()));
        let bytes: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
        match image::RgbaImage::from_raw(img.width() as u32, img.height() as u32, bytes).map(|i| i.save(&path)) {
            Some(Ok(())) => {
                log_activity(&self.home, &format!("Screenshot saved to {}", path.display()));
                self.say(format!("Saved {}", path.display()))
            }
            _ => self.say("Could not save the screenshot."),
        }
    }

    /// For testing: FERRY_SELFSHOT=/path.png saves a picture of this window after a few seconds, then quits.
    fn self_shot(&self, ctx: &egui::Context) {
        static ASKED: AtomicBool = AtomicBool::new(false);
        let Some(path) = ferry::guard::env_var("FERRY_SELFSHOT") else { return };
        let secs: f64 = ferry::guard::env_var("FERRY_SELFSHOT_AFTER").and_then(|s| s.parse().ok()).unwrap_or(6.0);
        if ctx.input(|i| i.time) > secs && !ASKED.swap(true, Ordering::Relaxed) {
            ctx.request_screenshot(move |img| {
                let bytes: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
                if let Some(i) = image::RgbaImage::from_raw(img.width() as u32, img.height() as u32, bytes) {
                    let _ = i.save(path);
                }
                std::process::exit(0);
            });
        }
    }

    /// A new phone notification also pops up on this computer.
    fn announce_notes(&mut self) {
        let snap = self.agents.snapshot();
        for note in snap.notes.iter().take(snap.note_count.saturating_sub(self.noted).min(3) as usize).rev() {
            // "--" so a notification's own text can never be read as an option.
            let _ = std::process::Command::new("notify-send").args(["-a", "Ferry", "--", &format!("{} · {}", note.app, note.title), &note.text.replace('<', "‹")]).spawn();
        }
        self.noted = snap.note_count;
    }

    /// A new approval question: tell you even when this window is hidden or on another desktop. A system notification
    /// (notify-send on Linux; Windows is still to do), and the window asks for attention and tries to come forward.
    fn announce_asks(&mut self, ctx: &egui::Context) {
        let asks = self.agents.snapshot().asks;
        self.announced.retain(|id| asks.iter().any(|a| a.id == *id));
        let new: Vec<_> = asks.iter().filter(|a| !self.announced.contains(&a.id)).collect();
        for ask in new {
            self.announced.push(ask.id);
            let _ = std::process::Command::new("notify-send")
                .args(["-a", "Ferry", "-u", "critical", "-t", "30000", "-i", "dialog-question", &format!("{} asks: {}", ask.agent, ask.title), &format!("{}\nOpen Ferry to allow or deny. It is denied automatically after 30 seconds.", ask.detail)])
                .spawn();
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// The phone has its own Pause all and Read-only switches; show what it says (unless you just flipped one here).
    fn sync_rules(&mut self) {
        if self.toggled_at.elapsed() < Duration::from_secs(2) {
            return;
        }
        let rules = self.agents.snapshot().rules;
        if let Some(v) = rules["paused"].as_bool() {
            self.paused = v;
        }
        if let Some(v) = rules["readonly"].as_bool() {
            self.readonly = v;
        }
    }

    fn reload_log(&mut self) {
        if self.last_log.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_log = Instant::now();
        let text = fs::read_to_string(self.home.join("actions.log")).unwrap_or_default();
        self.log = text.lines().rev().take(60).map(String::from).collect();
    }
}

impl eframe::App for Ferry {
    /// Runs every frame before drawing: housekeeping and the newest picture from the decoder thread.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_secs(1));
        self.reload_log();
        self.sync_rules();
        self.announce_notes();
        self.announce_asks(ctx);
        self.self_shot(ctx);
        if !self.test_done && self.files.connected() {
            self.test_done = true;
            if let Some(dir) = ferry::guard::env_var("FERRY_TEST_SEND") {
                let paths = fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
                self.send_files(paths);
            }
            if let Some(text) = ferry::guard::env_var("FERRY_TEST_CLIP") {
                let _ = self.files.send_clip(&text, ferry::guard::env_var("FERRY_TEST_PASTE").is_some());
            }
            self.popped = ferry::guard::env_var("FERRY_POPOUT").is_some();
        }
        if let Some(text) = self.files.take_fresh_from_phone() {
            if self.files_view.direction != files_ui::Direction::ToPhone {
                ctx.copy_text(text);
                self.toast("Got text from the phone. It is on your clipboard.");
            }
        }
        if self.files.transfers().iter().any(|t| t.state == ferry::transfer::State::Active) {
            ctx.request_repaint_after(Duration::from_millis(150)); // keep the progress bars moving
        }
        if !self.started {
            self.started = true;
            files_ui::watch_clipboard(self.home.clone(), self.files.clone());
            keep_connected(self.home.clone(), ctx.clone(), self.frames.clone(), self.stream.clone(), self.notice.clone(), self.phone_name.clone(), self.ended.clone(), self.retry.clone(), self.hub.clone(), self.agents.clone());
        }
        let mut picture = self.frames.lock().unwrap().take();
        if self.agents.snapshot().protected.is_some() {
            // The last frames before the pause probably show the protected app: throw them away instead of freezing on them.
            picture = None;
            self.texture = None;
        }
        if let Some(img) = picture {
            if std::mem::take(&mut self.want_shot) {
                self.save_screenshot(&img);
            }
            match &mut self.texture {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => self.texture = Some(ctx.load_texture("screen", img, egui::TextureOptions::LINEAR)),
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if ui.input(|i| i.key_pressed(egui::Key::F11)) {
            self.fullscreen = !self.fullscreen;
        }
        // Leave full screen by itself if the phone goes away.
        let live = self.live();
        // The cable shows the screen by itself: tell the phone to stop its own pictures.
        let cable = live.as_ref().is_some_and(|s| s.via == Via::Usb);
        if self.watching && (cable || (self.page != Page::Phone && self.want_view.is_none() && !self.popped)) {
            self.agents.unwatch();
            self.watching = false;
            if !cable {
                self.texture = None; // an old picture must not pass for the phone's screen now
            }
        }
        if self.want_view.is_some_and(|t| t.elapsed() < Duration::from_secs(8)) && live.is_some() {
            (self.page, self.want_view) = (Page::Phone, None);
        } else if self.want_view.is_some_and(|t| t.elapsed() >= Duration::from_secs(8)) {
            self.want_view = None;
            self.toast("No picture from the phone. It needs the new Ferry app, switched on under Accessibility.");
        }
        let connected = live.is_some() || self.agents.snapshot().phone_linked;
        if connected && !self.was_live && self.page == Page::Pair {
            self.page = Page::Photos; // pairing worked: on to your phone
        }
        self.was_live = connected;
        if live.is_none() {
            self.fullscreen = false;
        } else if std::mem::take(&mut self.fullscreen_when_live) {
            self.fullscreen = true;
        }
        if self.fullscreen != self.fullscreen_applied {
            self.fullscreen_applied = self.fullscreen;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
        if let (true, Some(stream)) = (self.fullscreen, &live) {
            self.fullscreen_view(ui, stream);
            self.take_drops(ui);
            files_ui::drop_veil(ui, "Drop to send to your phone");
            self.call_popup(ui.ctx());
            return self.approvals(ui, true);
        }
        if let (true, Some(stream)) = (self.popped, &live) {
            let ctx = ui.ctx().clone();
            let stream = stream.clone();
            ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("ferry-popout"), egui::ViewportBuilder::default().with_title("Ferry · phone").with_inner_size([520.0, 960.0]).with_min_inner_size([360.0, 560.0]), |ui, _class| {
                self.popout_view(ui, &stream);
                if ui.input(|i| i.viewport().close_requested()) {
                    self.popped = false; // closing the window brings Control back
                }
            });
        }
        self.take_drops(ui);
        if std::mem::take(&mut self.pick_files) {
            self.files_view.pick(ui.ctx());
        }
        let (picked, no_chooser) = self.files_view.take_picked();
        self.send_files(picked);
        if no_chooser {
            self.toast("No file chooser here. Drag files onto this window instead.");
        }
        // Ctrl+V with files copied in the file manager. On the phone screen the keyboard handler already does this.
        if self.page != Page::Phone && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::V, pressed: true, modifiers, .. } if modifiers.command))) && !ui.ctx().memory(|m| m.focused().is_some()) {
            self.send_files(files_ui::clipboard_files());
        }
        theme::wallpaper(ui, ui.max_rect());
        // The phone's big screen takes the whole window; every other page keeps the phone on the left and the tabs on top.
        let framed = !(self.page == Page::Phone && live.is_some());
        if framed {
            self.phone_panel(ui);
        }
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(egui::Margin { left: 24, right: 24, top: 18, bottom: 22 })).show(ui, |ui| {
            if framed {
                self.tabs(ui);
            }
            match self.page {
            Page::Devices => self.devices_page(ui),
            Page::Device(id) => self.device_page(ui, id),
            Page::Pair => self.pair_state(ui),
            Page::Photos => self.photos_page(ui),
            Page::Messages => self.messages_page(ui),
            Page::Calls => self.calls_page(ui),
            Page::Phone => match &live {
                Some(stream) => {
                    self.control(ui, stream);
                    files_ui::drop_veil(ui, "Drop to send to your phone");
                }
                None => self.photos_page(ui),
            },
            Page::Files => {
                self.drop_zone(ui);
                let name = live.as_ref().map(|_| self.phone_name.lock().unwrap().clone());
                let mut auto = self.home.join("AUTO_CLIP").exists();
                if self.files_view.page(ui, &self.files, name.as_deref(), &mut auto) {
                    self.set_flag("AUTO_CLIP", auto);
                }
            }
            Page::Activity => self.activity_page(ui),
            Page::Settings => self.settings_page(ui),
            Page::Permissions => self.permissions_page(ui),
            }
        });
        self.call_popup(ui.ctx());
        self.approvals(ui, live.is_some());
        let note = self.toast.as_ref().filter(|(t, _)| t.elapsed() < Duration::from_secs(5) && self.page != Page::Phone).map(|(_, s)| s.clone());
        files_ui::transfers_card(ui.ctx(), &self.files, note.as_deref());
    }
}

impl Ferry {
    fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((Instant::now(), text.into()));
    }

    /// Sends files you dropped or chose. You started this, so nothing blocks it (the phone can still say no).
    fn send_files(&mut self, paths: Vec<PathBuf>) {
        if ferry::computer::busy() && !paths.is_empty() {
            return self.toast("Ignored: an agent was using this computer just then.");
        }
        let mut sent = 0;
        for p in paths {
            match self.files.send_file(&p) {
                Ok(_) => sent += 1,
                Err(e) => return self.toast(e),
            }
        }
        if sent > 0 {
            log_activity(&self.home, &format!("Sending {sent} file(s) to the phone"));
            self.toast(format!("Sending {sent} file{} to the phone. They land in Downloads/Ferry there.", if sent == 1 { "" } else { "s" }));
        }
    }

    fn take_drops(&mut self, ui: &egui::Ui) {
        let drops = files_ui::dropped(ui);
        self.send_files(drops);
    }

    /// Opens the phone's screen. If no video is running, the phone is woken and asked for pictures; no tap there.
    fn view_phone(&mut self) {
        // The cable already shows live video. Otherwise ask for pictures (the phone ignores it while "Start now" runs).
        match self.live() {
            Some(s) if s.via == Via::Usb => s.press(Button::Wake), // the picture is already there; just light the screen
            _ => {
                self.agents.watch();
                self.watching = true;
            }
        }
        if self.live().is_some() {
            self.page = Page::Phone;
        } else {
            self.want_view = Some(Instant::now());
            self.toast("Opening your phone's screen…");
        }
    }

    /// The Clipboard button on the Control tab: your computer's text goes to the phone and into the field with the cursor.
    fn send_computer_clipboard(&mut self) {
        if self.files_view.direction == files_ui::Direction::ToComputer {
            return self.toast("Clipboard is set to To computer. Change it on the Files tab.");
        }
        match files_ui::clipboard_text() {
            None => self.toast("Your computer's clipboard has no text."),
            Some(t) => match self.files.send_clip(&t, true) {
                Ok(()) => self.toast("Sent to the phone's clipboard and pasted where the cursor is."),
                Err(e) => self.toast(e),
            },
        }
    }

    /// A button on a rail, the full screen bar or the pop-out window.
    fn act(&mut self, stream: &Arc<Stream>, label: &str) {
        match label {
            "Back" => stream.press(Button::Back),
            "Home" => stream.press(Button::Home),
            "Apps" => stream.press(Button::Apps),
            "Screenshot" | "Shot" => self.want_shot = true,
            "Rotate" => {
                if let Err(e) = stream.rotate() {
                    self.say(e);
                }
            }
            "Vol +" => stream.press(Button::VolumeUp),
            "Vol −" => stream.press(Button::VolumeDown),
            "Power" => stream.press(Button::Power),
            "Wake" => stream.press(Button::Wake),
            "Clipboard" => self.send_computer_clipboard(),
            "Files" => {
                self.fullscreen = false;
                self.pick_files = true;
            }
            "Exit" => self.fullscreen = false,
            "Bring back" => self.popped = false,
            _ => {}
        }
    }

    /// A floating bar of buttons along the bottom of `area`.
    fn bar(ui: &mut egui::Ui, area: Rect, items: &[(Icon, &'static str)]) -> Option<&'static str> {
        let bar = Rect::from_center_size(pos2(area.center().x, area.bottom() - 50.0), vec2(items.len() as f32 * 66.0 + 24.0, 74.0));
        ui.painter().add(theme::shadow().as_shape(bar, 22.0));
        ui.painter().rect_filled(bar, 22.0, crate::theme::sheen(235));
        let mut action = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(12.0, 8.0))), |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.horizontal(|ui| {
                for (icon, label) in items {
                    if rail_button(ui, *icon, label) {
                        action = Some(*label);
                    }
                }
            });
        });
        action
    }

    /// Control in its own window (board: desktop-popout): the phone and a bar of buttons. Closing the window brings it back.
    fn popout_view(&mut self, ui: &mut egui::Ui, stream: &Arc<Stream>) {
        let ctx = ui.ctx().clone();
        theme::wallpaper(ui, ui.max_rect());
        let screen = ui.max_rect();
        let notice = match &self.toast {
            Some((t, s)) if t.elapsed() < Duration::from_secs(6) => s.clone(),
            _ => "Click to tap · drag to swipe · Ctrl+V a copied file to send".to_string(),
        };
        hint(ui, screen.min + vec2(12.0, 10.0), &notice, ink2());
        self.draw_phone(ui, &ctx, stream, Rect::from_min_max(screen.min + vec2(8.0, 44.0), screen.max - vec2(8.0, 100.0)), true);
        if let Some(label) = Self::bar(ui, screen, &[(Icon::Back, "Back"), (Icon::Home, "Home"), (Icon::Apps, "Apps"), (Icon::Clipboard, "Clipboard"), (Icon::Camera, "Shot"), (Icon::Expand, "Bring back")]) {
            self.act(stream, label);
        }
        self.take_drops(ui);
        files_ui::drop_veil(ui, "Drop to send to your phone");
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    /// An agent asks for your OK. It shows here on any page, except where the Agent tab already shows it.
    fn approvals(&mut self, ui: &egui::Ui, live: bool) {
        let on_agent_tab = live && self.page == Page::Phone && self.tab == Tab::Agent;
        let asks = self.agents.snapshot().asks;
        if asks.is_empty() || on_agent_tab {
            return;
        }
        let screen = ui.ctx().content_rect();
        egui::Area::new(egui::Id::new("asks")).order(egui::Order::Foreground).fixed_pos(pos2(screen.right() - 372.0, screen.top() + 20.0)).show(ui.ctx(), |ui| {
            for ask in &asks {
                let (rect, _) = ui.allocate_exact_size(vec2(348.0, 176.0), Sense::hover());
                if let Some(allow) = agent_ui::ask_card(ui, rect, ask) {
                    self.agents.answer(ask.id, allow);
                    ferry::mcp::log(&self.home, &format!("You {}: {} ({})", if allow { "approved" } else { "denied" }, ask.title, ask.agent));
                }
                ui.add_space(10.0);
            }
        });
    }

    /// The Agent tab: agents on the left, the phone with outlines in the middle, steps and approvals on the right.
    fn agent_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, stream: &Arc<Stream>, stage: Rect) {
        let snap = self.agents.snapshot();
        let (left, right) = (
            Rect::from_min_max(stage.min + vec2(16.0, 16.0), pos2(stage.min.x + 316.0, stage.max.y - 16.0)),
            Rect::from_min_max(pos2(stage.max.x - 356.0, stage.min.y + 16.0), stage.max - vec2(16.0, 16.0)),
        );
        let mid = Rect::from_min_max(pos2(left.right() + 12.0, stage.min.y + 70.0), pos2(right.left() - 12.0, stage.max.y - 30.0));
        self.draw_phone(ui, ctx, stream, mid, false);
        ui.painter().text(pos2(mid.center().x, mid.bottom() + 14.0), Align2::CENTER_CENTER, "Live view. The orange outline shows what an agent is about to touch.", FontId::proportional(12.5), ink3());

        // Take over / Pause all agents, above the phone.
        let paused = self.paused;
        let y = stage.min.y + 20.0;
        let (a, b) = (Rect::from_center_size(pos2(mid.center().x - 90.0, y + 18.0), vec2(150.0, 36.0)), Rect::from_center_size(pos2(mid.center().x + 76.0, y + 18.0), vec2(164.0, 36.0)));
        if agent_ui::button(ui, a, if snap.take_over { "Hand back" } else { "Take over" }, if snap.take_over { Color32::WHITE } else { ink2() }, if snap.take_over { BLUE } else { crate::theme::tint(16) }) {
            self.agents.take_over(!snap.take_over);
            if !snap.take_over {
                self.tab = Tab::Control; // you drive now
            }
        }
        if agent_ui::button(ui, b, if paused { "Resume agents" } else { "Pause all agents" }, if paused { Color32::WHITE } else { RED }, if paused { GREEN } else { Color32::from_rgba_unmultiplied(0xD9, 0x2D, 0x20, 30) }) {
            self.agents.pause_all(!paused);
            self.paused = !paused;
            self.toggled_at = Instant::now();
        }
        if stream.via == Via::Usb && !snap.phone_linked {
            hint(ui, pos2(mid.left(), mid.bottom() - 4.0), "USB only: agents are off until the phone app is linked. Open Ferry on the phone, on this Wi-Fi.", RED);
        }
        agent_ui::agents_panel(ui, left, &snap, &self.agents);
        let home = self.home.clone();
        agent_ui::steps_panel(ui, right, &snap, &self.agents, &mut |line| ferry::mcp::log(&home, &line));
    }
}

// ---- Small drawn widgets ----

/// A button for a rail: icon on top, label under it.
fn rail_button(ui: &mut egui::Ui, icon: Icon, label: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(66.0, 58.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 12.0, crate::theme::tint(12));
    }
    icons::paint(ui.painter(), pos2(rect.center().x, rect.top() + 21.0), 21.0, icon, ink2());
    ui.painter().text(pos2(rect.center().x, rect.bottom() - 11.0), Align2::CENTER_CENTER, label, theme::semi_font(11.0), ink2());
    resp.clicked()
}

/// A floating glass rail of buttons. `groups` are separated by a thin line.
fn rail(ui: &mut egui::Ui, at: Pos2, groups: &[&[(Icon, &str)]]) -> Option<String> {
    let buttons: usize = groups.iter().map(|g| g.len()).sum();
    let size = vec2(82.0, buttons as f32 * 58.0 + (groups.len() - 1) as f32 * 17.0 + 16.0);
    let rect = Rect::from_min_size(at - vec2(0.0, size.y / 2.0), size);
    ui.painter().add(theme::shadow().as_shape(rect, 20.0));
    ui.painter().rect_filled(rect, 20.0, crate::theme::sheen(225));
    ui.painter().rect_stroke(rect, 20.0, Stroke::new(1.0, crate::theme::sheen(230)), egui::StrokeKind::Inside);
    let mut clicked = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 8.0))), |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        for (gi, group) in groups.iter().enumerate() {
            if gi > 0 {
                ui.add_space(8.0);
                let (r, _) = ui.allocate_exact_size(vec2(66.0, 1.0), Sense::hover());
                ui.painter().rect_filled(r, 0.0, crate::theme::tint(22));
                ui.add_space(8.0);
            }
            for (icon, label) in group.iter() {
                if rail_button(ui, *icon, label) {
                    clicked = Some(label.to_string());
                }
            }
        }
    });
    clicked
}

/// A pill-shaped switch like "Control | Agent". The active choice is a white pill. Returns true when changed.
fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, at: Pos2, value: &mut T, items: &[(T, &str, bool)]) -> bool {
    let widths: Vec<f32> = items.iter().map(|(_, l, dot)| 36.0 + l.len() as f32 * 8.2 + if *dot { 16.0 } else { 0.0 }).collect();
    let total: f32 = widths.iter().sum::<f32>() + 8.0;
    let rect = Rect::from_min_size(at, vec2(total, 42.0));
    ui.painter().rect_filled(rect, 21.0, crate::theme::sheen(120));
    ui.painter().rect_stroke(rect, 21.0, Stroke::new(1.0, crate::theme::sheen(200)), egui::StrokeKind::Inside);
    let mut changed = false;
    let mut x = rect.left() + 4.0;
    for (i, (v, label, dot)) in items.iter().enumerate() {
        let seg = Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(widths[i], 34.0));
        let resp = ui.interact(seg, ui.scope_id().with(("seg", *label)), Sense::click());
        let active = *value == *v;
        if active {
            ui.painter().add(theme::shadow().as_shape(seg, 17.0));
            ui.painter().rect_filled(seg, 17.0, theme::surface());
        }
        let color = if active { ink() } else { ink3() };
        ui.painter().text(seg.center() - vec2(if *dot { 6.0 } else { 0.0 }, 0.0), Align2::CENTER_CENTER, label, theme::semi_font(14.0), color);
        if *dot {
            ui.painter().circle_filled(pos2(seg.right() - 17.0, seg.center().y), 4.0, theme::AGENT);
        }
        if resp.clicked() && !active {
            *value = *v;
            changed = true;
        }
        x += widths[i];
    }
    changed
}

/// A glass pill with plain text, like the click-to-tap hint.
fn hint(ui: &mut egui::Ui, at: Pos2, text: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(13.0), color);
    let size = galley.size() + vec2(28.0, 16.0);
    let rect = Rect::from_min_size(at, size);
    ui.painter().rect_filled(rect, size.y / 2.0, crate::theme::sheen(190));
    ui.painter().galley(rect.min + vec2(14.0, 8.0), galley, color);
}

impl Ferry {
    /// Header, then a big glass stage with the phone in the middle and a rail of buttons on each side.
    fn control(&mut self, ui: &mut egui::Ui, stream: &Arc<Stream>) {
        let ctx = ui.ctx().clone();
        if let Some(app) = self.agents.snapshot().protected {
            // The picture freezes on its last frame while paused, so say why.
            ui.label(RichText::new(format!("Paused on a protected screen ({app}). Press Home or Back to leave it.")).size(13.0).color(RED));
        }
        if ui.link("‹ Back").clicked() {
            self.page = Page::Photos;
        }
        let width = ui.available_width();

        // Header: device name left, Control | Agent in the middle, the live connection on the right.
        let (_, head) = ui.allocate_space(vec2(width, 54.0));
        ui.painter().text(head.left_top() + vec2(0.0, 6.0), Align2::LEFT_TOP, self.phone_name.lock().unwrap().as_str(), theme::semi_font(19.0), ink());
        // Over Ferry anywhere: say so, and whether the path is direct or through a relay (relayed video may be throttled).
        let anywhere = self.hub.as_ref().and_then(|h| h.anywhere_path()).map(|p| format!(" · anywhere, {p}")).unwrap_or_default();
        let ms = stream.stats.latency_ms().map_or("– ms".to_string(), |m| format!("{m} ms"));
        let via_text = format!("{}{anywhere} · {ms} · {} fps", stream.way(), stream.stats.fps.load(Ordering::Relaxed));
        ui.painter().circle_filled(head.left_top() + vec2(5.0, 40.0), 4.0, GREEN);
        ui.painter().text(head.left_top() + vec2(15.0, 40.0), Align2::LEFT_CENTER, {
            let agents: Vec<String> = self.agents.snapshot().agents.iter().map(|a| if a.working() { format!("{}: {}", a.name, a.task) } else { a.name.clone() }).collect();
            if agents.is_empty() { format!("Connected · {via_text}") } else { format!("Connected · {via_text} · Agent: {}", agents.join(", ")) }
        }, FontId::proportional(13.0), ink3());
        let seg_width = 36.0 * 2.0 + 15.0 * 8.2 + 16.0 + 8.0;
        let mut tab = self.tab;
        segmented(ui, pos2(head.center().x - seg_width / 2.0, head.top() + 4.0), &mut tab, &[(Tab::Control, "Control", false), (Tab::Agent, "Agent", true)]);
        self.tab = tab;
        let pop = Rect::from_min_size(pos2(head.right() - 276.0, head.top() + 4.0), vec2(130.0, 40.0));
        let presp = ui.interact(pop, ui.scope_id().with("popout"), Sense::click());
        ui.painter().rect_filled(pop, 20.0, crate::theme::sheen(if presp.hovered() { 235 } else { 170 }));
        ui.painter().rect_stroke(pop, 20.0, Stroke::new(1.0, crate::theme::tint(18)), egui::StrokeKind::Inside);
        icons::paint(ui.painter(), pos2(pop.left() + 24.0, pop.center().y), 17.0, Icon::Apps, ink2());
        ui.painter().text(pos2(pop.left() + 42.0, pop.center().y), Align2::LEFT_CENTER, "Pop out", theme::semi_font(14.0), ink2());
        if presp.clicked() {
            self.popped = true;
        }
        let full = Rect::from_min_size(pos2(head.right() - 138.0, head.top() + 4.0), vec2(138.0, 40.0));
        let resp = ui.interact(full, ui.scope_id().with("fullscreen"), Sense::click());
        ui.painter().rect_filled(full, 20.0, crate::theme::sheen(if resp.hovered() { 235 } else { 170 }));
        ui.painter().rect_stroke(full, 20.0, Stroke::new(1.0, crate::theme::tint(18)), egui::StrokeKind::Inside);
        icons::paint(ui.painter(), pos2(full.left() + 24.0, full.center().y), 17.0, Icon::Expand, ink2());
        ui.painter().text(pos2(full.left() + 42.0, full.center().y), Align2::LEFT_CENTER, "Fullscreen", theme::semi_font(14.0), ink2());
        if resp.clicked() {
            self.popped = false;
            self.fullscreen = true;
        }

        let (stage, _) = ui.allocate_exact_size(vec2(width, ui.available_height()), Sense::hover());
        ui.painter().add(theme::shadow().as_shape(stage, 28.0));
        ui.painter().rect_filled(stage, 28.0, crate::theme::sheen(150));
        ui.painter().rect_stroke(stage, 28.0, Stroke::new(1.0, crate::theme::sheen(220)), egui::StrokeKind::Inside);

        if self.tab == Tab::Agent {
            return self.agent_view(ui, &ctx, stream, stage);
        }
        if self.popped {
            let c = stage.center();
            ui.painter().text(pos2(c.x, c.y - 36.0), Align2::CENTER_CENTER, "Control is in its own window", theme::semi_font(22.0), ink());
            ui.painter().text(pos2(c.x, c.y - 6.0), Align2::CENTER_CENTER, "Closing that window brings it back here.", FontId::proportional(14.0), ink3());
            if agent_ui::button(ui, Rect::from_center_size(pos2(c.x - 80.0, c.y + 42.0), vec2(140.0, 38.0)), "Bring back", Color32::WHITE, BLUE) {
                self.popped = false;
            }
            if agent_ui::button(ui, Rect::from_center_size(pos2(c.x + 80.0, c.y + 42.0), vec2(140.0, 38.0)), "Show window", ink2(), crate::theme::tint(16)) {
                ctx.send_viewport_cmd_to(egui::ViewportId::from_hash_of("ferry-popout"), egui::ViewportCommand::Focus);
            }
            return;
        }
        if self.agents.snapshot().take_over {
            let r = Rect::from_min_size(stage.min + vec2(20.0, 56.0), vec2(190.0, 36.0));
            if agent_ui::button(ui, r, "Hand back to agents", Color32::WHITE, BLUE) {
                self.agents.take_over(false);
            }
        }

        // The phone: as big as the stage allows, nearly square corners.
        let area = Rect::from_min_max(stage.min + vec2(0.0, 12.0), stage.max - vec2(0.0, 66.0));
        let notice = match &self.toast {
            Some((t, s)) if t.elapsed() < Duration::from_secs(6) => s.clone(),
            _ => self.notice.lock().unwrap().clone(),
        };
        hint(ui, stage.min + vec2(20.0, 16.0), if notice.is_empty() { "Click to tap · drag to swipe · scroll to scroll · copy a file and press Ctrl+V to send it" } else { &notice }, ink2());
        let phone = self.draw_phone(ui, &ctx, stream, area, true);

        // The two rails.
        let y = stage.center().y - 8.0;
        let left_x = (phone.left() - 22.0 - 82.0).max(stage.left() + 16.0);
        let right_x = (phone.right() + 22.0).min(stage.right() - 98.0);
        let left = rail(ui, pos2(left_x, y), &[&[(Icon::Back, "Back"), (Icon::Home, "Home"), (Icon::Apps, "Apps")], &[(Icon::Camera, "Screenshot"), (Icon::Rotate, "Rotate")]]);
        let right = rail(ui, pos2(right_x, y), &[&[(Icon::Clipboard, "Clipboard"), (Icon::File, "Files")], &[(Icon::VolumeUp, "Vol +"), (Icon::VolumeDown, "Vol −"), (Icon::Power, "Wake"), (Icon::Power, "Power")]]);
        for label in left.into_iter().chain(right) {
            self.act(stream, &label);
        }

        // Type to the phone, under it.
        let row = Rect::from_center_size(pos2(stage.center().x, stage.bottom() - 40.0), vec2(460.0, 44.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
            ui.horizontal(|ui| {
                let edit = ui.add(egui::TextEdit::singleline(&mut self.typed).hint_text("Type to your phone").desired_width(row.width() - 92.0).margin(egui::Margin::symmetric(14, 11)));
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (theme::primary(ui, "Send").clicked() || enter) && !self.typed.is_empty() {
                    stream.text(&std::mem::take(&mut self.typed));
                }
            });
        });
    }

    /// Draws the phone's screen as big as `area` allows, and handles the mouse and keyboard on it. Returns where it is.
    fn draw_phone(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, stream: &Arc<Stream>, area: Rect, interactive: bool) -> Rect {
        let hidden = self.agents.snapshot().protected.is_some();
        let Some(tex) = self.texture.as_ref().filter(|_| !hidden) else {
            ui.painter().text(area.center(), Align2::CENTER_CENTER, if hidden { "Hidden: a protected screen is open on the phone" } else { "Starting the picture…" }, FontId::proportional(15.0), ink3());
            return area;
        };
        let [w, h] = tex.size();
        let scale = ((area.width() - 8.0) / w as f32).min((area.height() - 8.0) / h as f32);
        let phone = Rect::from_center_size(area.center(), vec2(w as f32 * scale, h as f32 * scale));
        let resp = ui.interact(phone, ui.scope_id().with("screen"), if interactive { Sense::click_and_drag() } else { Sense::hover() });
        ui.painter().add(egui::epaint::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(55) }.as_shape(phone, 8.0));
        ui.painter().rect_filled(phone.expand(3.0), 9.0, Color32::from_rgb(0x1A, 0x1F, 0x2B)); // thin bezel
        egui::Image::new(tex).corner_radius(6).paint_at(ui, phone);
        if interactive {
            self.mouse(ui, ctx, stream, &resp, phone, scale);
            self.keyboard(ui, stream);
        }
        if let Some(p) = self.agents.snapshot().preview {
            let sc = self.agents.snapshot().screen;
            agent_ui::outline(ui, phone, scale, stream.size(), if sc.0 > 0 { sc } else { stream.screen_size() }, &p);
        }
        phone
    }

    /// Full screen: the phone covers the whole window, top to bottom. Move the mouse to the bottom edge for the buttons. Esc leaves.
    fn fullscreen_view(&mut self, ui: &mut egui::Ui, stream: &Arc<Stream>) {
        let ctx = ui.ctx().clone();
        let screen = ui.max_rect();
        ui.painter().rect_filled(screen, 0.0, Color32::from_rgb(0x0B, 0x0E, 0x14));
        let phone = self.draw_phone(ui, &ctx, stream, screen, true);
        // The buttons never cover the phone: your typing bar and keyboard are at its bottom.
        if (screen.width() - phone.width()) / 2.0 >= 116.0 {
            let y = screen.center().y;
            let left = rail(ui, pos2(phone.left() - 100.0, y), &[&[(Icon::Back, "Back"), (Icon::Home, "Home"), (Icon::Apps, "Apps")], &[(Icon::Camera, "Screenshot"), (Icon::Rotate, "Rotate"), (Icon::Expand, "Exit")]]);
            let right = rail(ui, pos2(phone.right() + 18.0, y), &[&[(Icon::Clipboard, "Clipboard"), (Icon::File, "Files")], &[(Icon::VolumeUp, "Vol +"), (Icon::VolumeDown, "Vol −"), (Icon::Power, "Wake"), (Icon::Power, "Power")]]);
            for label in left.into_iter().chain(right) {
                self.act(stream, &label);
            }
        } else {
            // A sideways phone fills the width: the bar comes only when the mouse touches the very top, and stays
            // while the mouse is on it.
            let id = egui::Id::new("fullscreen bar");
            let pointer = ui.input(|i| i.pointer.hover_pos());
            let was = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
            let open = pointer.is_some_and(|p| p.y < screen.top() + if was { 95.0 } else { 6.0 });
            ui.data_mut(|d| d.insert_temp(id, open));
            if open {
                let items = [(Icon::Back, "Back"), (Icon::Home, "Home"), (Icon::Apps, "Apps"), (Icon::Clipboard, "Clipboard"), (Icon::File, "Files"), (Icon::Camera, "Screenshot"), (Icon::Rotate, "Rotate"), (Icon::VolumeUp, "Vol +"), (Icon::VolumeDown, "Vol −"), (Icon::Power, "Wake"), (Icon::Power, "Power"), (Icon::Expand, "Exit")];
                let top = Rect::from_min_size(screen.min, vec2(screen.width(), 96.0));
                if let Some(label) = Self::bar(ui, top, &items) {
                    self.act(stream, label);
                }
            }
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.fullscreen = false;
        }
    }

    /// Your keyboard types straight into the phone, like a keyboard plugged into it. It stays out of the way while a text box
    /// in this window (like "Type to your phone") has the keyboard.
    fn keyboard(&mut self, ui: &egui::Ui, stream: &Arc<Stream>) {
        if ui.ctx().memory(|m| m.focused().is_some()) {
            return;
        }
        let events = ui.input(|i| i.events.clone());
        let has_paste = events.iter().any(|e| matches!(e, egui::Event::Paste(_)));
        for event in events {
            match event {
                // Ctrl+V with files copied in the file manager sends the files to the phone; with text it types the text.
                egui::Event::Paste(t) => {
                    let files = files_ui::clipboard_files();
                    if files.is_empty() { stream.text(&t) } else { self.send_files(files) }
                }
                egui::Event::Key { key: egui::Key::V, pressed: true, modifiers, .. } if modifiers.command && !has_paste => {
                    let files = files_ui::clipboard_files();
                    self.send_files(files);
                }
                egui::Event::Text(t) => stream.text(&t),
                egui::Event::Key { key, pressed: true, modifiers, .. } if !modifiers.command => match key {
                    egui::Key::Backspace => stream.edit("backspace"),
                    egui::Key::Delete => stream.edit("delete"),
                    egui::Key::ArrowLeft => stream.edit("left"),
                    egui::Key::ArrowRight => stream.edit("right"),
                    // Enter sends, Shift+Enter is a new line. Over USB a plain Enter key only makes a new line in chat apps,
                    // so ask the Ferry app on the phone (when it is linked) to press Send.
                    egui::Key::Enter if !modifiers.shift && stream.usb() && self.agents.snapshot().phone_linked => {
                        self.agents.ask_phone(serde_json::json!({"op": "edit", "action": "enter"}));
                    }
                    egui::Key::Enter => stream.edit(if modifiers.shift { "newline" } else { "enter" }),
                    _ => {}
                },
                _ => {}
            }
        }
    }

    /// Click = tap, drag = swipe, wheel = scroll.
    fn mouse(&mut self, ui: &egui::Ui, ctx: &egui::Context, stream: &Arc<Stream>, resp: &egui::Response, rect: egui::Rect, scale: f32) {
        let (pressed, down, released, pos, wheel) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.primary_released(), i.pointer.interact_pos(), i.smooth_scroll_delta().y));
        if let Some(pos) = pos {
            let (x, y) = (((pos.x - rect.min.x) / scale) as i32, ((pos.y - rect.min.y) / scale) as i32);
            if resp.hovered() && pressed {
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id); // typing now goes to the phone
                    }
                });
                self.touching = true;
                self.last_touch = (x, y);
                self.marks.push((pos, Instant::now()));
                stream.touch(0, x, y);
            } else if self.touching && down && (x, y) != self.last_touch {
                self.last_touch = (x, y);
                stream.touch(2, x, y);
            }
            if self.touching && released {
                self.touching = false;
                stream.touch(1, x, y);
            }
            if resp.hovered() && wheel.abs() > 0.5 && self.last_scroll.elapsed() > Duration::from_millis(250) {
                self.last_scroll = Instant::now();
                stream.scroll(x, y, -wheel);
            }
        }
        self.marks.retain(|(_, t)| t.elapsed() < Duration::from_millis(450));
        for (pos, t) in &self.marks {
            let k = t.elapsed().as_secs_f32() / 0.45;
            ui.painter().circle_filled(*pos, 8.0 + 22.0 * k, Color32::from_rgba_unmultiplied(0x0A, 0x63, 0xE8, ((1.0 - k) * 110.0) as u8));
        }
        if !self.marks.is_empty() {
            ctx.request_repaint();
        }
    }

    /// The pairing screen.
    fn pair_state(&mut self, ui: &mut egui::Ui) {
        if let Some(hub) = self.hub.clone() {
            self.pairing.show(ui, &hub);
        } else {
            empty(ui, "Cannot listen for phones", "Ferry could not open a network port. Check your firewall. USB still works.");
        }
        // Agents work before the picture does, so the way to stop them must be here too.
        if self.agents.snapshot().phone_linked {
            ui.add_space(8.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Agents can use the phone now, without the picture.").size(12.5).color(ink2()));
                if ui.button(if self.paused { "Resume agents" } else { "Pause all agents" }).clicked() {
                    self.paused = !self.paused;
                    self.agents.pause_all(self.paused);
                    self.toggled_at = Instant::now();
                }
            });
        }
        let notice = self.notice.lock().unwrap().clone();
        if !notice.is_empty() {
            ui.add_space(8.0);
            ui.vertical_centered(|ui| ui.label(RichText::new(notice).size(12.5).color(RED)));
        }
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::heading("Settings"));
        theme::glass_frame().show(ui, |ui| {
            ui.set_width(ui.available_width().min(760.0));
            let mut dark = self.home.join("DARK").exists();
            if setting_row(ui, "Dark theme", "Easier on the eyes at night.", &mut dark, GREEN) {
                self.set_flag("DARK", dark);
                theme::apply(ui.ctx(), dark);
            }
            if self.home.join("WIRELESS_ADB").exists() {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(theme::semi("Fast mode over Wi-Fi is on", 15.0).color(ink()));
                    if theme::quiet(ui, "Turn off").clicked() {
                        let said = stream::wireless_off(&self.home).err().unwrap_or_else(|| "Fast Wi-Fi mode is off.".into());
                        self.toast(said);
                    }
                });
                ui.label(theme::muted("It uses wireless debugging on your phone. Turn it off before using a network you do not trust."));
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(theme::semi("Phones", 15.0).color(ink()));
                if theme::quiet(ui, "Manage phones").clicked() {
                    self.page = Page::Devices;
                }
            });
            ui.separator();
            ui.label(theme::muted(&format!("Ferry {}. Settings and logs are kept in {}.", env!("CARGO_PKG_VERSION"), self.home.display())));
        });
    }

    fn activity_page(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::muted("Connections and what you did, and every action an agent takes. Newest first; agent times are UTC."));
        ui.add_space(8.0);
        theme::glass_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let events = home::events(&self.home, 80);
            egui::ScrollArea::vertical().show(ui, |ui| {
                if events.is_empty() && self.log.is_empty() {
                    ui.label(theme::muted("Nothing yet. Connect a phone and it shows up here."));
                }
                for (secs, text) in &events {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                        let (icon, color) = if text.contains("disconnected") { (Icon::Phone, ink3()) } else if text.contains("connected") { (Icon::Phone, GREEN) } else { (Icon::Camera, BLUE) };
                        ui.painter().rect_filled(r, 10.0, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30));
                        icons::paint(ui.painter(), r.center(), 17.0, icon, color);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.label(theme::semi(text, 14.5).color(ink()));
                            ui.label(theme::muted(&ago(*secs)));
                        });
                    });
                    ui.add_space(4.0);
                }
                if !self.log.is_empty() {
                    ui.add_space(8.0);
                    ui.label(theme::semi("AGENT ACTIONS", 11.5).color(ink3()));
                }
                for (when, what) in self.log.iter().filter_map(|l| agent_line(l)) {
                    let bad = what.contains("refused or failed") || what.contains("[refused") || what.contains("[failed") || what.contains("denied");
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(when).monospace().size(12.0).color(ink3()));
                        ui.label(RichText::new(&what).size(13.5).color(if bad { RED } else if what.contains("approved") { GREEN } else { ink2() }));
                    });
                }
            });
        });
    }

    fn permissions_page(&mut self, ui: &mut egui::Ui) {
        // Right after an agent clicked or typed on this computer, nothing here can be loosened: an agent must not switch
        // off its own limits through this window. Tightening (Pause all, Read-only on) always works.
        let busy = self.agents.computer_busy();
        if busy {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            theme::section(ui, "Lessons", |ui| {
                ui.label(theme::muted("Teach agents by showing them: record yourself doing it on the phone (USB cable needed). Agents find lessons with phone_lessons.").size(12.5));
                let connected = self.live().is_some();
                self.lesson_controls(ui, connected);
            });
            theme::section(ui, "Safety", |ui| {
                let mut changed = None;
                if setting_row(ui, "Pause all agents", "Stops every agent until you switch it off.", &mut self.paused, RED) {
                    changed = Some(("STOP", self.paused));
                }
                if setting_row(ui, "Read-only", "Agents can look, but not tap or type.", &mut self.readonly, GREEN) {
                    changed = Some(("READONLY", self.readonly));
                }
                if busy && changed.is_some_and(|(_, on)| !on) {
                    (self.paused, self.readonly) = (self.home.join("STOP").exists(), self.home.join("READONLY").exists());
                    changed = None;
                }
                if let Some((name, on)) = changed {
                    self.toggled_at = Instant::now();
                    if name == "STOP" {
                        self.agents.pause_all(on); // the STOP file and the phone's own switch
                    } else {
                        self.set_flag(name, on);
                        self.agents.set_phone_rule("readonly", serde_json::json!(on));
                    }
                }
                let mut wait = !self.home.join("NO_TAP_WAIT").exists();
                if setting_row(ui, "Pause 0.7 s before each tap", "Time to see it and stop it.", &mut wait, GREEN) && !busy {
                    self.set_flag("NO_TAP_WAIT", !wait);
                }
            });
            theme::section(ui, "This computer", |ui| {
                let mut on = self.home.join(ferry::agents::COMPUTER_ON).exists();
                if setting_row(ui, "Let agents use this computer", "Agents may see this screen, click, scroll and type here. Pause all agents stops them; every action shows in Activity.", &mut on, theme::AGENT) && !(busy && on) {
                    self.set_flag(ferry::agents::COMPUTER_ON, on);
                }
            });
            self.connect_card(ui);
            theme::section(ui, "What agents may do", |ui| {
                if busy {
                    ui.disable(); // see above
                }
                let rules = self.agents.snapshot().rules;
                if rules["rules"].is_null() {
                    ui.label(theme::muted("Connect your phone to see and change these."));
                }
                for (key, name) in [("rule_read", "Read the screen"), ("rule_act", "Tap, swipe and type"), ("rule_notif", "Read notifications"), ("rule_send", "Send messages and calls"), ("rule_talk", "Read texts and call history"), ("rule_files", "Files and photos")] {
                    let Some(current) = rules["rules"][key].as_str() else { continue };
                    ui.horizontal(|ui| {
                        ui.label(theme::semi(name, 15.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (word, color) = match current {
                                "allow" => ("Allow", GREEN),
                                "ask" => ("Ask", theme::AGENT),
                                _ => ("Block", RED),
                            };
                            let resp = ui.add(egui::Button::new(RichText::new(word).color(color).strong()).fill(Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30)).corner_radius(16).min_size(vec2(86.0, 32.0)));
                            if resp.on_hover_text("Click to change. Ask waits 30 seconds, then says no.").clicked() {
                                let next = match current { "allow" => "ask", "ask" => "block", _ => "allow" };
                                self.agents.set_phone_rule(key, serde_json::json!(next));
                            }
                        });
                    });
                }
            });
            self.agents_cards(ui);
            egui::CollapsingHeader::new(theme::semi("Advanced", 14.0)).show(ui, |ui| {
                ui.set_width(ui.available_width().min(720.0));
                ui.label(theme::semi("Allowed sensitive apps (ADB only)", 15.0));
                ui.label(theme::muted("Only for agents run over ADB. Otherwise choose protected apps on the phone."));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.allow).hint_text("com.example.app").desired_width(ui.available_width() - 90.0).margin(egui::Margin::symmetric(10, 8)));
                    if theme::quiet(ui, "Save").clicked() {
                        let _ = fs::write(self.home.join("allow.txt"), self.allow.replace(',', "\n"));
                    }
                });
            });
        });
    }
}

/// One actions.log line as (date and time in UTC, what happened). Agent tool calls are logged as `phone_tap {..}`, the
/// only record of an action that worked, so they are put into words and never left out.
fn agent_line(line: &str) -> Option<(String, String)> {
    let (when, what) = line.split_once(' ')?;
    let (day, time) = when.split_once('T')?;
    let what = match what.split_once(' ') {
        Some((tool, rest)) if tool.starts_with("phone_") => {
            let done = match tool {
                "phone_ui" => "Read the screen",
                "phone_screenshot" => "Took a screenshot",
                "phone_wait" => "Waited for the screen",
                "phone_tap" => "Tapped",
                "phone_swipe" => "Swiped",
                "phone_long_press" => "Long press",
                "phone_drag" => "Dragged",
                "phone_type" => "Typed",
                "phone_key" => "Pressed a key",
                "phone_open_app" => "Opened an app",
                "phone_devices" => "Checked the connection",
                _ => tool,
            };
            match rest.strip_prefix("REFUSED/FAILED: ") {
                Some(why) => format!("{done}: refused or failed. {why}"),
                None if rest == "{}" => done.to_string(),
                None => format!("{done} {rest}"),
            }
        }
        _ => what.to_string(),
    };
    Some((format!("{} {}", day.get(5..)?, time.get(..5)?), what.chars().take(160).collect()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_agent_action_stays_visible_and_readable() {
        let words = |l| super::agent_line(l).map(|(_, w)| w);
        assert_eq!(super::agent_line("2026-11-29T17:55:52Z phone_ui {}"), Some(("11-29 17:55".into(), "Read the screen".into())));
        assert_eq!(words(r#"2026-11-29T17:55:52Z phone_tap {"x":1,"y":2}"#).unwrap(), r#"Tapped {"x":1,"y":2}"#);
        assert_eq!(words("2026-11-29T17:55:52Z phone_ui REFUSED/FAILED: no phone").unwrap(), "Read the screen: refused or failed. no phone");
        assert_eq!(words("2026-11-29T17:55:52Z You approved: Send? (helper)").unwrap(), "You approved: Send? (helper)");
        assert_eq!(words("broken"), None);
    }
}

fn empty(ui: &mut egui::Ui, title: &str, detail: &str) {
    centered_card(ui, |ui| {
        ui.label(theme::heading(title));
        ui.label(theme::muted(detail));
    });
}

fn centered_card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space((ui.available_height() * 0.25).min(160.0));
    ui.vertical_centered(|ui| {
        theme::glass_frame().show(ui, |ui| {
            ui.set_max_width(460.0);
            add(ui);
        });
    });
}

/// A row with a title, a grey explanation and a switch on the right. Returns true when it was flipped.
fn setting_row(ui: &mut egui::Ui, title: &str, detail: &str, on: &mut bool, colour: Color32) -> bool {
    let mut flipped = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - 70.0);
            ui.label(theme::semi(title, 15.5));
            ui.label(theme::muted(detail));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            flipped = switch(ui, on, colour).changed();
        });
    });
    flipped
}

fn switch(ui: &mut egui::Ui, on: &mut bool, colour: Color32) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(48.0, 30.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    ui.painter().rect_filled(rect, 15.0, Color32::from_rgb(0xC9, 0xCE, 0xD8).lerp_to_gamma(colour, t));
    let knob = pos2(egui::lerp((rect.left() + 15.0)..=(rect.right() - 15.0), t), rect.center().y);
    ui.painter().circle_filled(knob, 12.0, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn main() -> eframe::Result {
    // Dragging a file onto the window does not work on Wayland (the window library has no drag-and-drop there yet), so use
    // the X11 compatibility layer when there is one. FERRY_WAYLAND=1 keeps the native Wayland window.
    if cfg!(target_os = "linux") && std::env::var_os("DISPLAY").is_some() && std::env::var_os("FERRY_WAYLAND").is_none() {
        std::env::remove_var("WAYLAND_DISPLAY");
    }
    let icon = image::load_from_memory(include_bytes!("../assets/icon-256.png")).expect("a bundled icon").to_rgba8();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_maximized(true)
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([980.0, 680.0])
            .with_title("Ferry")
            .with_app_id("ferry") // matches ferry.desktop, which is how the dock finds the icon
            .with_icon(egui::IconData { width: icon.width(), height: icon.height(), rgba: icon.into_raw() }),
        // Show each picture as soon as it is ready instead of waiting for the screen's refresh and queueing frames.
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            surface: eframe::egui_wgpu::SurfaceConfig { present_mode: eframe::wgpu::PresentMode::AutoNoVsync, desired_maximum_frame_latency: Some(1) },
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native("Ferry", options, Box::new(|cc| Ok(Box::new(Ferry::new(cc)))))
}
