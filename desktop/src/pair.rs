//! "Pair a phone" (board: desktop-pair): a QR code to scan with the Ferry app, or the phone's address and code typed here.

use crate::theme::{self, semi_font, BLUE, GREEN, ink, ink2, ink3, RED};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontFamily, Rect, RichText, Sense, Stroke};
use ferry::pairing::{Hub, Status};
use qrcode::{Color, QrCode};
use std::time::{Duration, Instant};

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
        PairView { tab: Tab::Qr, scope: Where::SameWifi, made: None, qr: None, address: String::new(), code: String::new(), last_search: None, last_sweep: None }
    }

    /// A fresh invite and its picture. The old QR code stops working at once.
    fn refresh(&mut self, ctx: &egui::Context, hub: &Hub) {
        let url = hub.new_invite().to_url();
        if let Some(path) = ferry::guard::env_var("FERRY_INVITE_FILE") {
            let _ = std::fs::write(path, &url); // for testing the phone side without a camera
        }
        let qr = QrCode::new(url.as_bytes()).expect("the invite fits in a QR code");
        let (n, quiet, px) = (qr.width(), 2usize, 8usize);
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
        let image = egui::ColorImage::new([side, side], pixels);
        self.qr = Some(ctx.load_texture("pair-qr", image, egui::TextureOptions::NEAREST));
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

                theme::glass_frame().fill(crate::theme::sheen(235)).show(ui, |ui| {
                    ui.set_width(540.0);
                    ui.horizontal(|ui| {
                        switch_pill(ui, &mut self.scope, &[(Where::SameWifi, "Same Wi-Fi", true), (Where::Anywhere, "Anywhere", false)]);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            switch_pill(ui, &mut self.tab, &[(Tab::Code, "Enter code", true), (Tab::Qr, "Scan QR", true)]);
                        });
                    });
                    ui.add_space(14.0);
                    ui.vertical_centered(|ui| {
                        if self.tab == Tab::Qr {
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
                        if theme::quiet(ui, "Copy command").clicked() {
                            ui.ctx().copy_text(cmd);
                        }
                    });
                }
            });
        });
    }

    /// Phones paired before: connect again with one click, no code.
    fn qr_side(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, hub: &Hub) {
        ui.label(theme::bold("Scan with your phone", 20.0).color(ink()));
        ui.label(theme::muted("Nothing to type. The code inside refreshes every few minutes."));
        ui.add_space(12.0);
        if let Some(tex) = &self.qr {
            let (rect, _) = ui.allocate_exact_size(vec2(276.0, 276.0), Sense::hover());
            ui.painter().add(theme::shadow().as_shape(rect, 22.0));
            ui.painter().rect_filled(rect, 22.0, theme::surface());
            ui.painter().rect_stroke(rect, 22.0, Stroke::new(1.0, crate::theme::tint(20)), egui::StrokeKind::Inside);
            egui::Image::new(tex).corner_radius(14).paint_at(ui, rect.shrink(12.0));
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
