//! "Pair a phone" (board: desktop-pair): a QR code to scan with the Ferry app, or the phone's address and code typed here.

use crate::theme::{self, semi_font, BLUE, GREEN, ink, ink2, ink3, RED};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontFamily, Rect, RichText, Sense, Stroke};
use ferry::pairing::{Hub, Status};
use qrcode::{Color, QrCode};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Always the newest phone app, so the computer app never carries an old one around.
const APK_URL: &str = "https://github.com/Vecnasurvivor/ferry/releases/latest/download/ferry-android.apk";

const LIFETIME: Duration = Duration::from_secs(5 * 60);

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Qr,
    Code,
}

#[derive(PartialEq, Clone, Copy)]
enum Where {
    SameWifi,
    Anywhere,
}

pub struct PairView {
    tab: Tab,
    scope: Where,
    made: Option<Instant>,
    qr: Option<egui::TextureHandle>,
    address: String,
    code: String,
    last_search: Option<Instant>,
    last_sweep: Option<Instant>,
    get_app_qr: Option<egui::TextureHandle>,
    /// What "Install over USB" is doing; empty until it is clicked.
    usb_install: Arc<Mutex<String>>,
}

/// A QR code picture of `text`, dark on white.
fn qr_texture(ctx: &egui::Context, name: &str, text: &str) -> egui::TextureHandle {
    // Level L = fewest modules, so the biggest squares on screen; a screen is clean, it needs no repair data. Quiet border of 4 as the standard asks.
    let qr = QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::L).expect("the text fits in a QR code");
    let (n, quiet, px) = (qr.width(), 4usize, 8usize);
    let side = (n + 2 * quiet) * px;
    let mut pixels = vec![Color32::WHITE; side * side];
    for (i, c) in qr.to_colors().into_iter().enumerate() {
        if c == Color::Dark {
            let (mx, my) = ((i % n + quiet) * px, (i / n + quiet) * px);
            for y in my..my + px {
                for x in mx..mx + px {
                    pixels[y * side + x] = Color32::from_rgb(0x11, 0x15, 0x1C);
                }
            }
        }
    }
    ctx.load_texture(name, egui::ColorImage::new([side, side], pixels), egui::TextureOptions::NEAREST)
}

/// Puts the phone app on a phone plugged in with USB debugging on: download the newest, `adb install`, open it.
fn install_over_usb(status: Arc<Mutex<String>>) {
    use ferry::adb::output_within;
    let say = |s: String| *status.lock().unwrap() = s;
    if !crate::stream::usb_phone() {
        return say("No phone found on the cable. On the phone: Settings > About phone, tap Build number 7 times, then Developer options > USB debugging on. Plug it in, tap Allow when it asks about this computer, and try again.".into());
    }
    say("Downloading the newest phone app…".into());
    let apk = std::env::temp_dir().join("ferry-android.apk");
    let mut curl = std::process::Command::new("curl"); // built into Windows 10 and 11 too
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut curl, 0x0800_0000); // no console window
    if !output_within(curl.args(["-fsSL", "-o"]).arg(&apk).arg(APK_URL), Duration::from_secs(180)).is_ok_and(|o| o.status.success()) {
        return say("Could not download the phone app. Check the internet connection and try again.".into());
    }
    say("Installing on your phone. Watch the phone in case it asks you something.".into());
    let out = output_within(crate::stream::adb_command().args(["install", "-r"]).arg(&apk), Duration::from_secs(180));
    let _ = std::fs::remove_file(&apk);
    match out {
        Ok(o) if o.status.success() => {
            let _ = output_within(crate::stream::adb_command().args(["shell", "am", "start", "-n", "com.ferry.app/.MainActivity"]), Duration::from_secs(10));
            say("Done: Ferry is open on your phone. Follow its cards, then scan the QR code above.".into());
        }
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).to_string() + &String::from_utf8_lossy(&o.stdout);
            say(if err.contains("UPDATE_INCOMPATIBLE") {
                "An older test version of Ferry is on the phone. Uninstall it there first, then try again.".into()
            } else {
                format!("The phone said no ({}). On a Samsung, turn off Auto Blocker under Settings > Security and privacy, install, then turn it back on.", err.trim().lines().last().unwrap_or("no reason given"))
            });
        }
        Err(e) => say(format!("adb did not answer ({e}). Unplug the phone, plug it in again and try once more.")),
    }
}

/// A small pill switch. Items are (value, label, enabled). Returns true if the value changed.
fn switch_pill<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, items: &[(T, &str, bool)]) -> bool {
    let widths: Vec<f32> = items.iter().map(|(_, l, _)| 30.0 + l.len() as f32 * 7.6).collect();
    let (rect, _) = ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 8.0, 38.0), Sense::hover());
    ui.painter().rect_filled(rect, 19.0, crate::theme::tint(12));
    let (mut x, mut changed) = (rect.left() + 4.0, false);
    for (i, (v, label, enabled)) in items.iter().enumerate() {
        let seg = Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(widths[i], 30.0));
        let resp = ui.interact(seg, ui.scope_id().with(("pill", *label)), if *enabled { Sense::click() } else { Sense::hover() });
        let active = *value == *v;
        if active {
            ui.painter().add(theme::shadow().as_shape(seg, 15.0));
            ui.painter().rect_filled(seg, 15.0, theme::surface());
        }
        let color = if !*enabled { ink3().gamma_multiply(0.5) } else if active { ink() } else { ink3() };
        ui.painter().text(seg.center(), Align2::CENTER_CENTER, label, semi_font(13.5), color);
        if !*enabled {
            resp.on_hover_text("Coming in a later phase");
        } else if resp.clicked() && !active {
            *value = *v;
            changed = true;
        }
        x += widths[i];
    }
    changed
}

impl PairView {
    pub fn new() -> Self {
        PairView { tab: Tab::Qr, scope: Where::SameWifi, made: None, qr: None, address: String::new(), code: String::new(), last_search: None, last_sweep: None, get_app_qr: None, usb_install: Arc::default() }
    }

    /// A fresh invite and its picture. The old QR code stops working at once.
    fn refresh(&mut self, ctx: &egui::Context, hub: &Hub) {
        let url = hub.new_invite().to_url();
        if let Some(path) = ferry::guard::env_var("FERRY_INVITE_FILE") {
            let _ = std::fs::write(path, &url); // for testing the phone side without a camera
        }
        self.qr = Some(qr_texture(ctx, "pair-qr", &url));
        self.made = Some(Instant::now());
    }

    pub fn show(&mut self, ui: &mut egui::Ui, hub: &Hub) {
        let ctx = ui.ctx().clone();
        hub.pairing_screen_open();
        if self.made.is_none_or(|t| t.elapsed() > LIFETIME) {
            self.refresh(&ctx, hub);
        }
        ctx.request_repaint_after(Duration::from_secs(1));

        // While the QR code is up, look for a phone that scanned it. The phone may not be able to reach this computer
        // (a firewall often drops that), but this computer can reach the phone. First the neighbours it knows, then
        // every address in its own network, once in a while.
        if !matches!(hub.status(), Status::Asking(_)) && self.last_search.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            self.last_search = Some(Instant::now());
            let sweep = self.made.is_some_and(|m| m.elapsed() > Duration::from_secs(8)) && self.last_sweep.is_none_or(|t| t.elapsed() > Duration::from_secs(20));
            if sweep {
                self.last_sweep = Some(Instant::now());
            }
            hub.find_scanning_phone(sweep);
        }

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::semi("Pair a phone", 17.0));
                let paired = hub.paired().len();
                let (text, color) = if paired == 0 { ("No phone paired yet".to_string(), ink3()) } else { (format!("{paired} phone{} paired", if paired == 1 { "" } else { "s" }), GREEN) };
                ui.label(theme::semi(&text, 12.5).color(color).background_color(crate::theme::tint(12)));
            });
            ui.add_space(26.0);

            ui.vertical_centered(|ui| {
                ui.label(theme::bold("Scan to pair. Nothing to type.", 32.0).color(ink()));
                ui.add_space(14.0);
                ui.allocate_ui(vec2(520.0, 0.0), |ui| {
                    ui.set_width(520.0);
                    step(ui, "1", "Open Ferry on your phone", "Install the Android app and grant control access.", true);
                    step(ui, "2", "Tap Scan QR code", "Your phone connects as soon as it reads the code.", true);
                    step(ui, "3", "Point it at this screen", "Then tap Allow on the phone to finish.", false);
                });
                ui.add_space(18.0);
                if hub.paired().is_empty() {
                    self.get_app(ui, &ctx);
                    ui.add_space(14.0);
                }

                theme::glass_frame().fill(crate::theme::sheen(235)).show(ui, |ui| {
                    ui.set_width(540.0);
                    ui.horizontal(|ui| {
                        switch_pill(ui, &mut self.scope, &[(Where::SameWifi, "Same Wi-Fi", true), (Where::Anywhere, "Anywhere", true)]);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            switch_pill(ui, &mut self.tab, &[(Tab::Code, "Enter code", true), (Tab::Qr, "Scan QR", true)]);
                        });
                    });
                    ui.add_space(14.0);
                    ui.vertical_centered(|ui| {
                        if self.scope == Where::Anywhere {
                            // ponytail: the first pairing needs the same network (the QR code carries a local address);
                            // pairing over the internet from the start would need the computer's iroh key in the QR code.
                            ui.label(theme::bold("Anywhere is already on", 20.0).color(ink()));
                            ui.add_space(6.0);
                            ui.label(theme::muted("Pair once on the same Wi-Fi. After that your phone reaches this computer from any network, mobile data included, end-to-end encrypted. It is in beta."));
                            ui.add_space(10.0);
                            if theme::primary(ui, "Pair on the same Wi-Fi").clicked() {
                                self.scope = Where::SameWifi;
                            }
                        } else if self.tab == Tab::Qr {
                            self.qr_side(ui, &ctx, hub);
                        } else {
                            self.code_side(ui, hub);
                        }
                    });
                });
                ui.add_space(14.0);
                let (text, color) = match hub.status() {
                    Status::Waiting => ("Waiting for your phone.".to_string(), ink3()),
                    Status::Asking(p) => (format!("{p} scanned. Tap Allow on the phone."), BLUE),
                    Status::Denied(p) => (format!("{p} was not allowed. Make a new code to try again."), RED),
                    Status::Failed(e) => (e, RED),
                    Status::Connected(p) => (format!("{p} is connected."), GREEN),
                };
                ui.label(theme::semi(&text, 14.0).color(color));
                ui.add_space(8.0);
                ui.label(theme::muted("Plugged in with USB? Ferry picks the cable up on its own."));
                // A firewall that drops new connections is the usual reason a phone never shows up.
                if hub.paired().is_empty() && std::fs::read_to_string("/etc/ufw/ufw.conf").is_ok_and(|t| t.lines().any(|l| l.trim() == "ENABLED=yes")) {
                    let cmd = format!("sudo ufw allow from 192.168.0.0/16 to any port {}:{} proto tcp", hub.port, hub.port + 19);
                    ui.add_space(12.0);
                    theme::glass_frame().show(ui, |ui| {
                        ui.set_max_width(540.0);
                        ui.label(theme::semi("Your firewall may block the phone", 15.0));
                        ui.label(theme::muted("ufw is on. If the phone cannot find this computer, allow Ferry on your home network once, then scan again:"));
                        ui.label(RichText::new(&cmd).monospace().size(12.5).color(ink2()));
                        ui.horizontal(|ui| {
                            if theme::primary(ui, "Allow it for me").clicked() {
                                // pkexec asks for the computer's password in its own window; Ferry never sees it.
                                let (a, b) = (hub.port.to_string() + ":" + &(hub.port + 19).to_string(), "192.168.0.0/16");
                                let _ = std::process::Command::new("pkexec").args(["ufw", "allow", "from", b, "to", "any", "port", &a, "proto", "tcp"]).spawn();
                            }
                            if theme::quiet(ui, "Copy command").clicked() {
                                ui.ctx().copy_text(cmd);
                            }
                        });
                    });
                }
            });
        });
    }

    /// No phone app yet? Scan this with the phone's camera to download it, or install it over the cable.
    fn get_app(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tex = self.get_app_qr.get_or_insert_with(|| qr_texture(ctx, "get-app-qr", APK_URL)).clone();
        theme::glass_frame().show(ui, |ui| {
            ui.set_width(540.0);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(112.0, 112.0), Sense::hover());
                egui::Image::new(&tex).corner_radius(8).paint_at(ui, rect);
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.label(theme::semi("No Ferry on the phone yet?", 15.0));
                    ui.label(theme::muted("Scan this with the phone's camera to download it. Or plug the phone in with USB debugging on, and Ferry installs it for you."));
                    ui.label(theme::muted("If Google Play Protect blocks it: tap More details, then Install anyway. Ferry is not on the Play Store yet, and Play Protect warns about every app it does not know."));
                    ui.add_space(6.0);
                    let status = self.usb_install.lock().unwrap().clone();
                    let busy = status.ends_with('…') || status.starts_with("Installing");
                    if ui.add_enabled(!busy, egui::Button::new("Install over USB")).clicked() {
                        *self.usb_install.lock().unwrap() = "Looking for the phone…".into();
                        let s = self.usb_install.clone();
                        std::thread::spawn(move || install_over_usb(s));
                    }
                    if !status.is_empty() {
                        ui.label(theme::muted(&status));
                    }
                });
            });
        });
    }

    /// Phones paired before: connect again with one click, no code.
    fn qr_side(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, hub: &Hub) {
        ui.label(theme::bold("Scan with your phone", 20.0).color(ink()));
        ui.label(theme::muted("Nothing to type. The code inside refreshes every few minutes."));
        ui.add_space(12.0);
        if let Some(tex) = &self.qr {
            // Whole pixels per square (never a fraction): blurred or uneven squares are what make cheap phone cameras fail.
            let ppp = ui.ctx().pixels_per_point();
            let per = ((300.0 * ppp) / tex.size()[0] as f32 * 8.0).floor().max(1.0) / 8.0; // screen pixels per texture pixel, in steps of 1/8 => whole per square
            let side = tex.size()[0] as f32 * per / ppp;
            let (rect, _) = ui.allocate_exact_size(vec2(side + 24.0, side + 24.0), Sense::hover());
            ui.painter().add(theme::shadow().as_shape(rect, 22.0));
            ui.painter().rect_filled(rect, 22.0, Color32::WHITE);
            ui.painter().rect_stroke(rect, 22.0, Stroke::new(1.0, crate::theme::tint(20)), egui::StrokeKind::Inside);
            egui::Image::new(tex).fit_to_exact_size(vec2(side, side)).paint_at(ui, Rect::from_center_size(rect.center(), vec2(side, side)));
        }
        ui.add_space(10.0);
        let left = LIFETIME.saturating_sub(self.made.map_or(LIFETIME, |t| t.elapsed())).as_secs();
        ui.label(theme::muted(&format!("New code in {}:{:02}", left / 60, left % 60)));
        if theme::quiet(ui, "Refresh").clicked() {
            self.refresh(ctx, hub);
        }
    }

    fn code_side(&mut self, ui: &mut egui::Ui, hub: &Hub) {
        ui.label(theme::bold("Enter the phone's code", 20.0).color(ink()));
        ui.label(theme::muted("On the phone tap Enter a code instead, then type what it shows."));
        ui.add_space(10.0);
        ui.allocate_ui(vec2(320.0, 0.0), |ui| {
            ui.set_width(320.0);
            ui.label(theme::semi("Phone address", 14.0).color(ink2()));
            ui.add(egui::TextEdit::singleline(&mut self.address).hint_text("192.168.1.42:8768").desired_width(320.0).margin(egui::Margin::symmetric(12, 10)));
            ui.label(theme::muted("The address under “Phone address” on the phone."));
            ui.add_space(6.0);
            ui.label(theme::semi("Pairing code", 14.0).color(ink2()));
            ui.add(egui::TextEdit::singleline(&mut self.code).hint_text("KQ7M 2XD9 WB4R N6HT").font(egui::TextStyle::Monospace).desired_width(320.0).margin(egui::Margin::symmetric(12, 10)));
            ui.label(theme::muted("16 characters, shown on the phone. Dashes are optional."));
            ui.add_space(8.0);
            let ready = !self.address.trim().is_empty() && self.code.chars().filter(|c| c.is_ascii_alphanumeric()).count() == 16;
            if ui.add_enabled(ready, egui::Button::new(RichText::new("Pair phone").color(Color32::WHITE).family(FontFamily::Name("InterSemi".into()))).fill(BLUE).corner_radius(theme::R_MD).min_size(vec2(320.0, 44.0))).clicked() {
                hub.connect_with_code(&self.address, &self.code);
            }
        });
    }
}

/// A numbered step; `line` draws the thin connector down to the next one.
fn step(ui: &mut egui::Ui, n: &str, title: &str, detail: &str, line: bool) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(30.0, 44.0), Sense::hover());
        let c = pos2(rect.center().x, rect.top() + 15.0);
        if line {
            ui.painter().line_segment([pos2(c.x, c.y + 16.0), pos2(c.x, c.y + 40.0)], Stroke::new(1.0, crate::theme::tint(30)));
        }
        ui.painter().circle_filled(c, 14.0, theme::surface());
        ui.painter().circle_stroke(c, 14.0, Stroke::new(1.0, crate::theme::tint(25)));
        ui.painter().text(c, Align2::CENTER_CENTER, n, semi_font(13.5), ink());
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(theme::semi(title, 15.0).color(ink()));
            ui.label(theme::muted(detail));
        });
    });
    ui.add_space(2.0);
}
