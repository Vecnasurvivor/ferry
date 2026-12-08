//! My Devices: every paired phone, and one page of details for each. Ferry holds one connection at a time.

use crate::{ago, home::events, icons, icons::Icon, stream::Via, theme, theme::*, Ferry, Page};
use eframe::egui::{self, vec2, Color32, RichText, Sense};
use ferry::{link::KeyId, pairing::Paired, pairing::Status};

impl Ferry {
    fn is_connected(&self, p: &Paired) -> bool {
        // Over a USB cable the picture does not say which phone it is; the encrypted link does.
        self.agents.phone_name() == p.name || (self.live().is_some() && *self.phone_name.lock().unwrap() == p.name)
    }

    /// When this phone last connected over Wi-Fi, from the activity log. (A USB cable alone does not say which phone.)
    fn last_connected(&self, p: &Paired) -> Option<String> {
        let start = format!("{} connected · ", p.name);
        events(&self.home, 500).into_iter().find(|(_, t)| t.starts_with(&start)).map(|(secs, _)| ago(secs))
    }

    pub fn devices_page(&mut self, ui: &mut egui::Ui) {
        let Some(hub) = self.hub.clone() else { return self.pair_state(ui) };
        ui.label(theme::heading("My Devices"));
        if let Status::Failed(why) = hub.status() {
            ui.label(RichText::new(why).size(13.0).color(RED));
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().min(760.0);
            let phones = hub.paired();
            if phones.is_empty() {
                ui.label(theme::muted("No phone is paired yet."));
            }
            for p in &phones {
                let on = self.is_connected(p);
                theme::glass_frame().show(ui, |ui| {
                    ui.set_width(width - 40.0);
                    ui.horizontal(|ui| {
                        phone_badge(ui, if on { GREEN } else { ink3() });
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(theme::semi(&p.name, 17.0).color(ink()));
                            let line = match (on, self.last_connected(p)) {
                                (true, _) => "Connected".to_string(),
                                (false, Some(t)) => format!("Not connected · last connected {t}"),
                                (false, None) => "Not connected".to_string(),
                            };
                            theme::status_dot(ui, if on { GREEN } else { ink3() }, &line);
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::quiet(ui, "Details").clicked() {
                                self.page = Page::Device(p.id);
                                self.confirm_forget = false;
                            }
                            if !on && theme::primary(ui, "Connect").clicked() {
                                hub.connect_known(p.id, true);
                            }
                        });
                    });
                });
            }
            ui.add_space(4.0);
            if theme::quiet(ui, if phones.is_empty() { "Pair a phone" } else { "Pair another phone" }).clicked() {
                self.page = Page::Pair;
            }
        });
    }

    pub fn device_page(&mut self, ui: &mut egui::Ui, id: KeyId) {
        let phone = self.hub.as_ref().and_then(|h| h.paired().into_iter().find(|p| p.id == id));
        let (Some(hub), Some(p)) = (self.hub.clone(), phone) else {
            self.page = Page::Devices; // it was forgotten
            return;
        };
        if ui.link("‹ My Devices").clicked() {
            self.page = Page::Devices;
        }
        let on = self.is_connected(&p);
        let live = self.live().filter(|_| on);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().min(760.0);
            ui.horizontal(|ui| {
                phone_badge(ui, if on { GREEN } else { ink3() });
                ui.label(theme::heading(&p.name));
            });
            theme::glass_frame().show(ui, |ui| {
                ui.set_width(width - 40.0);
                let connection = match (&live, on) {
                    (Some(s), _) if s.via == Via::Usb => s.way(),
                    (_, true) => "Same Wi-Fi",
                    _ => "Not connected",
                };
                row(ui, "Connection", connection);
                row(ui, "Last known address", if p.addr.is_empty() { "Not seen yet" } else { &p.addr });
                if !on {
                    row(ui, "Last connected", &self.last_connected(&p).unwrap_or_else(|| "No record".into()));
                }
                if let Status::Failed(why) = hub.status() {
                    ui.label(RichText::new(why).size(13.0).color(RED));
                }
            });
            theme::glass_frame().show(ui, |ui| {
                ui.set_width(width - 40.0);
                ui.label(theme::semi("What you can do now", 16.0));
                let files = on && self.files.connected();
                if !on {
                    ui.label(theme::muted("Connect the phone to use it."));
                } else if live.is_none() {
                    ui.label(theme::muted("For smooth video with sound, tap Start now on the phone. Viewing works without it."));
                }
                ui.horizontal_wrapped(|ui| {
                    if !on && theme::primary(ui, "Connect").clicked() {
                        hub.connect_known(p.id, true);
                    }
                    if (live.is_some() || files) && theme::primary(ui, "Open screen").clicked() {
                        self.view_phone();
                    }
                    if files && theme::quiet(ui, "Choose files").clicked() {
                        self.pick_files = true;
                    }
                    if files && theme::quiet(ui, "Share clipboard").clicked() {
                        self.send_computer_clipboard();
                    }
                    if theme::quiet(ui, "Agent access").clicked() {
                        self.page = Page::Permissions;
                    }
                });
            });
            // Forgetting means pairing again with a code, so it takes two clicks.
            ui.add_space(6.0);
            if !self.confirm_forget {
                if theme::quiet(ui, "Forget this phone").clicked() {
                    self.confirm_forget = true;
                }
            } else {
                ui.label(RichText::new(format!("Forget {}? To use it again you would pair it again.", p.name)).color(RED));
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("Forget").color(Color32::WHITE).strong()).fill(RED).min_size(vec2(0.0, 38.0))).clicked() {
                        hub.forget(p.id);
                        self.page = Page::Devices;
                    }
                    if theme::quiet(ui, "Keep it").clicked() {
                        self.confirm_forget = false;
                    }
                });
            }
        });
    }
}

fn phone_badge(ui: &mut egui::Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
    ui.painter().rect_filled(r, 12.0, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30));
    icons::paint(ui.painter(), r.center(), 22.0, Icon::Phone, color);
}

fn row(ui: &mut egui::Ui, what: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(theme::muted(what));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(theme::semi(value, 14.0)));
    });
}
