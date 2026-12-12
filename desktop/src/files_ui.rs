//! The Files page (clipboard part), the small transfers card, and the helpers for drops, the file chooser and the clipboard.
//! The work itself is in `ferry::transfer`; this only draws it and asks the system for files and clipboard text.

use crate::theme::{self, semi_font, BLUE, GREEN, ink, ink2, ink3, RED};
use eframe::egui::{self, vec2, Align2, Color32, RichText, Sense, Stroke};
use ferry::transfer::{size_text, Files, State};
use std::{
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

/// Which way the clipboard moves by itself. Files and buttons you press are never blocked by this.
#[derive(Clone, Copy, PartialEq)]
pub enum Direction {
    Both,
    ToPhone,
    ToComputer,
}

pub struct FilesView {
    pub direction: Direction,
    text: String,
    /// Files picked in the system file chooser come back on another thread.
    picked: Arc<Mutex<Vec<PathBuf>>>,
    picking: bool,
    /// The last thing that went wrong or worked, shown for a few seconds.
    flash: Option<(Instant, String)>,
}

/// The computer's clipboard as text, if it has any.
pub fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok().filter(|t| !t.is_empty())
}

/// A Ferry agent token (48 hex digits), alone or in its FERRY_AGENT_TOKEN= line, never leaves this computer by itself.
fn is_agent_token(text: &str) -> bool {
    let t = text.trim();
    t.contains("FERRY_AGENT_TOKEN") || (t.len() == 48 && t.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// While the AUTO_CLIP file exists and a phone is linked, whatever you copy here goes to the phone's clipboard, where
/// Gboard offers it. Only things copied after that point; nothing is saved to history.
pub fn watch_clipboard(home: PathBuf, files: Files) {
    thread::spawn(move || {
        let mut last: Option<String> = None;
        let mut told: Option<bool> = None; // what the phone was last told about the switch
        loop {
            thread::sleep(Duration::from_millis(600));
            if !files.connected() {
                told = None;
                last = None;
                continue;
            }
            let on = home.join("AUTO_CLIP").exists();
            if told != Some(on) && files.tell_auto(on).is_ok() {
                told = Some(on); // the phone sends its own copies while this is on
            }
            if !on {
                last = None;
                continue;
            }
            let now = clipboard_text().unwrap_or_default();
            let came_from_phone = || files.clips().first().is_some_and(|c| c.from_phone && c.text == now) || files.was_auto_from_phone(&now);
            if last.as_ref().is_some_and(|l| *l != now) && !now.is_empty() && !came_from_phone() && !is_agent_token(&now) {
                let _ = files.mirror_clip(&now);
            }
            last = Some(now);
        }
    });
}

/// Files copied in the file manager (Ctrl+C there), for when dragging a file onto the window does not reach the app.
pub fn clipboard_files() -> Vec<PathBuf> {
    arboard::Clipboard::new().ok().and_then(|mut c| c.get().file_list().ok()).unwrap_or_default()
}

/// Files dropped on this window since the last frame.
pub fn dropped(ui: &egui::Ui) -> Vec<PathBuf> {
    ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect())
}

/// A blue veil while files hover over the window, so it is clear where to let go.
pub fn drop_veil(ui: &egui::Ui, what: &str) {
    if ui.input(|i| i.raw.hovered_files.is_empty()) {
        return;
    }
    let r = ui.max_rect().shrink(10.0);
    ui.painter().rect_filled(r, 24.0, Color32::from_rgba_unmultiplied(0x0A, 0x63, 0xE8, 46));
    ui.painter().rect_stroke(r, 24.0, Stroke::new(3.0, BLUE), egui::StrokeKind::Inside);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, what, semi_font(24.0), BLUE);
}

/// Opens the system file chooser through the desktop portal (`chooser.py`, which needs python3 with PyGObject, as a normal
/// Linux desktop has). The portal closes the dialog the moment the program that asked goes away, so something has to stay
/// connected until you pick: that is the script. Other systems, or no PyGObject: drop files onto the window instead.
/// ponytail: the `rfd` crate does this on every system, add it if the extra download is wanted.
fn choose_files(out: Arc<Mutex<Vec<PathBuf>>>, ctx: egui::Context) {
    thread::spawn(move || {
        let child = Command::new("python3").args(["-c", include_str!("chooser.py")]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
        let mut files = vec![];
        let mut worked = false;
        if let Ok(mut child) = child {
            if let Some(stdout) = child.stdout.take() {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Some(p) = line.strip_prefix("file://") {
                        files.push(PathBuf::from(ferry::link::percent_decode(p)));
                    }
                }
            }
            worked = child.wait().map(|s| s.success()).unwrap_or(false);
        }
        let mut o = out.lock().unwrap();
        if !worked {
            o.push(PathBuf::new()); // two empty paths: no chooser here
        }
        o.extend(files);
        o.push(PathBuf::new()); // the empty marker tells the page the chooser is over (picked, cancelled or gave up)
        drop(o);
        ctx.request_repaint();
    });
}

fn chip(ui: &mut egui::Ui, text: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), semi_font(12.5), color);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(24.0, 8.0), Sense::hover());
    ui.painter().rect_filled(rect, rect.height() / 2.0, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 34));
    ui.painter().galley(rect.min + vec2(12.0, 4.0), galley, color);
}

impl FilesView {
    pub fn new() -> Self {
        FilesView { direction: Direction::Both, text: String::new(), picked: Arc::new(Mutex::new(vec![])), picking: false, flash: None }
    }

    /// Opens the system file chooser. What you pick comes back through `take_picked`.
    pub fn pick(&mut self, ctx: &egui::Context) {
        if !self.picking && cfg!(target_os = "linux") {
            self.picking = true;
            choose_files(self.picked.clone(), ctx.clone());
        }
    }

    /// Files picked since the last frame, and whether there turned out to be no chooser on this system.
    pub fn take_picked(&mut self) -> (Vec<PathBuf>, bool) {
        let mut p = self.picked.lock().unwrap();
        if p.is_empty() {
            return (vec![], false);
        }
        self.picking = false;
        let unavailable = p.iter().filter(|f| f.as_os_str().is_empty()).count() >= 2;
        (p.drain(..).filter(|f| !f.as_os_str().is_empty()).collect(), unavailable)
    }

    /// The clipboard page. `phone` is the connected phone's name, or None when no phone is linked.
    pub fn page(&mut self, ui: &mut egui::Ui, files: &Files, phone: Option<&str>, auto: &mut bool) -> bool {
        let linked = phone.is_some() && files.connected();
        let mut flipped = false;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // ---- Clipboard ----
            theme::section(ui, "Clipboard", |ui| {
                flipped = crate::setting_row(ui, "Send what I copy to the phone", "Everything you copy goes, passwords too.", auto, GREEN);
                ui.horizontal(|ui| {
                    for (d, label) in [(Direction::Both, "Both ways"), (Direction::ToPhone, "To phone"), (Direction::ToComputer, "To computer")] {
                        let on = self.direction == d;
                        let b = egui::Button::new(RichText::new(label).font(semi_font(13.5)).color(if on { Color32::WHITE } else { ink2() })).fill(if on { BLUE } else { crate::theme::tint(12) }).corner_radius(17).min_size(vec2(0.0, 34.0));
                        if ui.add(b).clicked() {
                            self.direction = d;
                        }
                    }
                });
                ui.add_space(6.0);
                let field = ui.add(egui::TextEdit::multiline(&mut self.text).hint_text("Type or paste text, Enter sends (Shift+Enter: new line)").desired_rows(2).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(12, 10)));
                ui.horizontal(|ui| {
                    let can_send = linked && self.direction != Direction::ToComputer;
                    let enter = can_send && field.has_focus() && !self.text.trim().is_empty() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                    if ui.add_enabled(can_send, egui::Button::new(RichText::new("Send to phone").color(Color32::WHITE).font(semi_font(14.0))).fill(BLUE).corner_radius(18).min_size(vec2(130.0, 36.0))).clicked() || enter {
                        let text = if self.text.trim().is_empty() { clipboard_text().unwrap_or_default() } else { self.text.trim_end().to_string() };
                        match files.send_clip(&text, false) {
                            Ok(()) => self.text.clear(),
                            Err(e) => self.flash = Some((Instant::now(), e)),
                        }
                    }
                    let can_get = linked && self.direction != Direction::ToPhone;
                    if ui.add_enabled(can_get, egui::Button::new(RichText::new("Get from phone").font(semi_font(14.0)).color(ink2())).fill(crate::theme::tint(14)).corner_radius(18).min_size(vec2(130.0, 36.0))).on_hover_text("Android lets an app read the clipboard only while it is open, so the phone may need a tap.").clicked() {
                        if let Err(e) = files.ask_phone_clip() {
                            self.flash = Some((Instant::now(), e));
                        }
                    }
                });
                let note = files.notice();
                let flash = self.flash.as_ref().filter(|(t, _)| t.elapsed() < Duration::from_secs(8)).map(|(_, s)| s.clone());
                if let Some(n) = flash.or(Some(note).filter(|n| !n.is_empty())) {
                    ui.label(RichText::new(n).size(12.5).color(ink3()));
                }
            });
            theme::section(ui, "Recent", |ui| {
                let clips = files.clips();
                if clips.is_empty() {
                    ui.label(theme::muted("Nothing yet."));
                }
                for (i, c) in clips.iter().take(8).enumerate() {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width() - 90.0);
                            ui.label(RichText::new(c.text.lines().next().unwrap_or("").chars().take(70).collect::<String>()).monospace().size(13.0).color(ink()));
                            ui.label(theme::muted(&format!("{} · {}", if c.from_phone { "From phone" } else { "To phone" }, crate::ago(c.at))).size(12.0));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.push_id(i, |ui| {
                                if theme::quiet(ui, "Copy").clicked() {
                                    ui.ctx().copy_text(c.text.clone());
                                }
                            });
                        });
                    });
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(theme::muted("History stays on this computer. Clear it any time.").size(12.0));
                    if !clips.is_empty() && ui.link("Clear").clicked() {
                        files.clear_history();
                    }
                });
            });
        });
        flipped
    }
}

/// Bottom right, on every screen, only when there is something to say: files going either way.
pub fn transfers_card(ctx: &egui::Context, files: &Files, note: Option<&str>) {
    let transfers = files.transfers();
    if transfers.is_empty() && note.is_none() {
        return;
    }
    egui::Area::new(egui::Id::new("transfers")).order(egui::Order::Foreground).anchor(Align2::RIGHT_BOTTOM, vec2(-20.0, -20.0)).show(ctx, |ui| {
        theme::glass_frame().show(ui, |ui| {
            ui.set_width(360.0);
            if let Some(note) = note {
                ui.label(theme::muted(note));
            }
            if transfers.is_empty() {
                return;
            }
            ui.horizontal(|ui| {
                ui.label(theme::semi("Files", 15.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.link("Open folder").clicked() {
                        let _ = std::fs::create_dir_all(files.dir());
                        let _ = Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" }).arg(files.dir()).spawn();
                    }
                    if ui.link("Clear finished").clicked() {
                        files.clear_finished();
                    }
                });
            });
            for t in transfers.iter().rev().take(5) {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width() - 190.0);
                        ui.label(theme::semi(&t.name, 14.5).color(ink()));
                        let failed = matches!(t.state, State::Failed(_));
                        let line = match &t.state {
                            State::Failed(why) => why.clone(),
                            _ => format!("{} · {}", if t.to_phone { "To phone" } else { "From phone" }, size_text(t.size)),
                        };
                        ui.label(RichText::new(line).size(12.5).color(if failed { RED } else { ink3() }));
                        if t.state == State::Active {
                            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                            ui.painter().rect_filled(bar, 3.0, crate::theme::tint(25));
                            let frac = if t.size == 0 { 0.0 } else { (t.done as f32 / t.size as f32).clamp(0.0, 1.0) };
                            ui.painter().rect_filled(egui::Rect::from_min_size(bar.min, vec2(bar.width() * frac, 6.0)), 3.0, BLUE);
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.push_id(t.id, |ui| match &t.state {
                            State::Active => {
                                if theme::quiet(ui, "Cancel").clicked() {
                                    files.cancel(t.id);
                                }
                                chip(ui, &format!("{}%", if t.size == 0 { 0 } else { t.done * 100 / t.size }), BLUE);
                            }
                            State::Done => chip(ui, if t.to_phone { "Sent" } else { "Received" }, GREEN),
                            State::Failed(_) => {
                                if t.to_phone && theme::quiet(ui, "Retry").clicked() {
                                    let _ = files.retry(t.id);
                                }
                                chip(ui, "Failed", RED);
                            }
                        });
                    });
                });
            }
        });
    });
}
