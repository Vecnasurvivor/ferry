//! The window's frame: your phone on the left (small screen, battery, notifications), the tabs along the top, and the
//! place to drop files. Design rules: one job per area, flat, one blue, and the phone itself takes a dropped file.

use crate::{ago, home, icons, icons::Icon, record, theme, theme::*, Ferry, Page};
use eframe::egui::{self, pos2, vec2, Rect, RichText, Sense, Stroke};
use std::sync::atomic::Ordering;

fn files_hovering(ui: &egui::Ui) -> bool {
    ui.input(|i| !i.raw.hovered_files.is_empty())
}

/// A dashed outline, or a solid blue one while files hover over the window.
fn drop_outline(ui: &egui::Ui, r: Rect, hovering: bool) {
    if hovering {
        ui.painter().rect_filled(r, 12.0, theme::selected());
        ui.painter().rect_stroke(r, 12.0, Stroke::new(2.0, theme::accent()), egui::StrokeKind::Inside);
        return;
    }
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    ui.painter().extend(egui::Shape::dashed_line(&corners, Stroke::new(1.0, ink3()), 6.0, 5.0));
}

impl Ferry {
    pub fn phone_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("phone")
            .exact_size(272.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::surface()).inner_margin(egui::Margin::same(18)))
            .show(ui, |ui| {
                let link = self.link_state();
                let snap = self.agents.snapshot();
                let connected = link.color == GREEN;
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new(&self.logo).fit_to_exact_size(vec2(26.0, 26.0)).corner_radius(7));
                    ui.label(theme::bold("Ferry", 17.0));
                });
                ui.add_space(6.0);
                ui.horizontal_top(|ui| {
                    self.mini_phone(ui, connected);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(theme::semi(&link.title, 15.0).color(ink()));
                        theme::status_dot(ui, link.color, if connected { "Connected" } else { "Not connected" });
                        if let Some((level, charging)) = snap.battery {
                            ui.label(theme::muted(&format!("Battery {level}%")));
                            if charging {
                                ui.label(theme::muted("Charging"));
                            }
                        }
                        ui.add_space(6.0);
                        let paired = self.hub.as_ref().is_some_and(|h| !h.paired().is_empty());
                        if (connected || self.live().is_some()) && theme::primary(ui, "Open screen").clicked() {
                            self.view_phone();
                        }
                        let off = self.home.join(ferry::agents::DISCONNECTED).exists();
                        if off {
                            ui.label(theme::muted("You disconnected Ferry."));
                            if theme::primary(ui, "Connect").clicked() {
                                self.set_flag(ferry::agents::DISCONNECTED, false);
                                self.retry.store(true, Ordering::Relaxed);
                            }
                        } else if connected && theme::quiet(ui, "Disconnect").clicked() {
                            self.set_flag(ferry::agents::DISCONNECTED, true);
                            if let Some(s) = self.live() {
                                s.close();
                            }
                            self.agents.close_link();
                        }
                        if !connected && !off && theme::primary(ui, if paired { "Connect" } else { "Pair a phone" }).clicked() {
                            self.page = if paired { Page::Devices } else { Page::Pair };
                        }
                        if self.live().is_none() && self.ended.load(Ordering::Relaxed) && theme::quiet(ui, "Reconnect").clicked() {
                            self.retry.store(true, Ordering::Relaxed);
                        }
                    });
                });
                if let Some(app) = &snap.protected {
                    ui.label(RichText::new(format!("Paused: a protected app is open on the phone ({app}).")).size(12.5).color(RED));
                }
                // Connected over USB only, files cannot go: say why.
                if connected && !self.files.connected() {
                    ui.label(theme::muted(link.detail).size(12.5));
                }
                if !connected {
                    ui.label(theme::muted(link.detail).size(12.5));
                    let last = home::events(&self.home, 200).into_iter().find(|(_, t)| t.contains(" connected · "));
                    if let Some((secs, _)) = last {
                        ui.label(theme::muted(&format!("Last connected {}", ago(secs))).size(12.5));
                    }
                }
                let notice = self.notice.lock().unwrap().clone();
                if !notice.is_empty() {
                    ui.label(theme::muted(&notice).size(12.5));
                }
                // Every connected agent stays listed for as long as it is connected, working or not.
                if self.paused {
                    theme::status_dot(ui, RED, "All agents are paused");
                }
                for a in &snap.agents {
                    let (color, doing) = if a.stopped {
                        (ink3(), "stopped".to_string())
                    } else if a.paused || self.paused {
                        (ink3(), "paused".to_string())
                    } else if a.working() {
                        (AGENT, a.task.clone())
                    } else {
                        (GREEN, "connected".to_string())
                    };
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.5, color);
                        ui.add(egui::Label::new(RichText::new(format!("{} · {doing}", a.name)).size(13.0).color(ink2())).truncate());
                    });
                }
                ui.add_space(10.0);
                ui.separator();
                ui.label(theme::semi("Notifications", 14.0).color(ink()));
                if snap.notes.is_empty() {
                    let words = if !connected { "Connect your phone to see them." } else if snap.notes_off { "To see them, open Ferry on your phone and tap Allow notifications." } else { "New ones appear here." };
                    ui.label(theme::muted(words).size(12.5));
                }
                self.notes_list(ui, &snap.notes);
            });
    }

    /// Record a lesson: show an agent how to do something. Start, stop, then name it so agents can find it (`phone_lessons`).
    pub fn lesson_controls(&mut self, ui: &mut egui::Ui, connected: bool) {
        enum Do {
            Start,
            Stop,
            Save,
            Discard,
        }
        let mut action = None;
        if let Some(r) = &self.recording {
            ui.add_space(6.0);
            let s = r.seconds();
            theme::status_dot(ui, RED, &format!("Recording {}:{:02}", s / 60, s % 60));
            if theme::primary(ui, "Stop recording").clicked() {
                action = Some(Do::Stop);
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        } else if let Some(n) = &mut self.naming {
            ui.add_space(6.0);
            ui.label(theme::semi("Name this lesson", 14.0).color(ink()));
            ui.add(egui::TextEdit::singleline(&mut n.name).desired_width(f32::INFINITY));
            ui.label(theme::muted("What does it teach?").size(12.5));
            ui.add(egui::TextEdit::multiline(&mut n.about).desired_rows(2).desired_width(f32::INFINITY));
            ui.horizontal(|ui| {
                if theme::primary(ui, "Save").clicked() {
                    action = Some(Do::Save);
                }
                if theme::quiet(ui, "Delete").clicked() {
                    action = Some(Do::Discard);
                }
            });
        } else if (connected || self.live().is_some()) && theme::quiet(ui, "Record a lesson").on_hover_text("Teach agents by showing them: records your phone's screen with touch dots (USB cable needed)").clicked() {
            action = Some(Do::Start);
        }
        match action {
            Some(Do::Start) => {
                let agents = self.agents.clone();
                match record::Recording::start(&ferry::lessons::dir(), std::sync::Arc::new(move || agents.snapshot().protected.is_some())) {
                    Ok(r) => self.recording = Some(r),
                    Err(e) => self.say(e),
                }
            }
            Some(Do::Stop) => {
                if let Some(r) = self.recording.take() {
                    let (video, seconds) = r.stop();
                    let stem = video.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    self.naming = Some(crate::Naming { video, seconds, name: format!("Lesson {}", stem.trim_start_matches("ferry-")), about: String::new() });
                }
            }
            Some(Do::Save) => {
                if let Some(n) = self.naming.take() {
                    match ferry::lessons::save(&n.video, n.name.trim(), n.about.trim(), n.seconds) {
                        Ok(()) => self.say(format!("Saved. Agents find it with phone_lessons: {}", n.video.display())),
                        Err(e) => self.say(format!("Could not save the lesson: {e}")),
                    }
                }
            }
            Some(Do::Discard) => {
                if let Some(n) = self.naming.take() {
                    let _ = std::fs::remove_file(&n.video);
                }
            }
            None => {}
        }
    }

    /// The small phone: its screen while it is shared. Click to open it; drop files on it to send them.
    fn mini_phone(&mut self, ui: &mut egui::Ui, connected: bool) {
        let (r, resp) = ui.allocate_exact_size(vec2(86.0, 178.0), Sense::click());
        let hovering = files_hovering(ui) && self.files.connected();
        ui.painter().rect_filled(r, 14.0, theme::device());
        let screen = r.shrink(4.0);
        ui.painter().rect_filled(screen, 11.0, if connected { theme::selected() } else { theme::surface() });
        let shared = self.texture.as_ref().filter(|_| self.live().is_some() && self.agents.snapshot().protected.is_none());
        if hovering {
            drop_outline(ui, screen, true);
            ui.painter().text(screen.center(), egui::Align2::CENTER_CENTER, "Drop to\nsend", egui::FontId::proportional(13.0), theme::accent());
        } else if let Some(tex) = shared {
            egui::Image::new(tex).corner_radius(11).paint_at(ui, screen);
        } else {
            icons::paint(ui.painter(), screen.center(), 28.0, Icon::Phone, if connected { theme::accent() } else { ink3() });
        }
        if resp.has_focus() || (resp.hovered() && connected) {
            ui.painter().rect_stroke(r, 14.0, Stroke::new(2.0, theme::accent()), egui::StrokeKind::Outside);
        }
        let resp = resp.on_hover_text(if connected { "Open your phone's screen" } else { "No phone connected" });
        if resp.clicked() && connected {
            self.view_phone();
        }
    }

    pub fn tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (page, label) in [(Page::Photos, "Photos"), (Page::Messages, "Messages"), (Page::Calls, "Calls"), (Page::Files, "Files"), (Page::Permissions, "Agents"), (Page::Activity, "Activity")] {
                let on = self.page == page;
                let text = theme::semi(label, 15.0).color(if on { theme::accent() } else { ink2() });
                let resp = ui.add(egui::Button::new(text).frame_when_inactive(false).min_size(vec2(0.0, 36.0)));
                if on {
                    let y = resp.rect.bottom() + 4.0;
                    ui.painter().line_segment([pos2(resp.rect.left() + 6.0, y), pos2(resp.rect.right() - 6.0, y)], Stroke::new(2.5, theme::accent()));
                }
                if resp.clicked() {
                    self.page = page;
                }
                ui.add_space(8.0);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let on = matches!(self.page, Page::Settings | Page::Devices | Page::Device(_) | Page::Pair);
                let (r, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                if on || resp.hovered() || resp.has_focus() {
                    ui.painter().rect_filled(r, 10.0, theme::selected());
                }
                icons::paint(ui.painter(), r.center(), 19.0, Icon::Gear, if on { theme::accent() } else { ink2() });
                if resp.on_hover_text("Settings and phones").clicked() {
                    self.page = Page::Settings;
                }
            });
        });
        ui.add_space(2.0);
        ui.separator();
    }

    /// On the Files tab: where to drop, and the two buttons that do the same without dragging.
    pub fn drop_zone(&mut self, ui: &mut egui::Ui) {
        let ready = self.files.connected();
        let hovering = files_hovering(ui) && ready;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(780.0), 92.0), Sense::hover());
        drop_outline(ui, r, hovering);
        let words = if ready { "Drop files here, or onto your phone" } else { "Connect your phone to send files" };
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, words, egui::FontId::proportional(15.0), if hovering { theme::accent() } else { ink3() });
        ui.horizontal(|ui| {
            if ready && theme::quiet(ui, "Choose files").clicked() {
                self.pick_files = true;
            }
            if ready && theme::quiet(ui, "Share clipboard").clicked() {
                self.send_computer_clipboard();
            }
        });
    }
}
