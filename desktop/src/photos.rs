//! Your phone's photos: newest first, small previews, and a click saves the full picture to Downloads/Ferry.

use crate::{theme, Ferry};
use eframe::egui::{self, vec2};
use serde_json::{json, Value};
use std::sync::mpsc;

#[derive(Default)]
pub struct Photos {
    items: Vec<(i64, String, egui::TextureHandle)>,
    next: i64,
    more: bool,
    waiting: Option<mpsc::Receiver<Value>>,
    asked: bool,
    problem: String,
    chosen: std::collections::HashSet<i64>,
    /// Delete was pressed once; a second press does it.
    sure: bool,
    deleting: Vec<(i64, mpsc::Receiver<Value>)>,
    saving: Vec<mpsc::Receiver<Value>>,
    /// The phone's folders: its id for it, name, how many pictures. `album` is the one shown; empty means all.
    albums: Vec<(String, String, u64)>,
    albums_waiting: Option<mpsc::Receiver<Value>>,
    album: String,
}

/// Standard base64, as the phone writes it. None if it is not.
pub(crate) fn unbase64(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut bits, mut n) = (Vec::with_capacity(s.len() / 4 * 3), 0u32, 0);
    for c in s.bytes().take_while(|&c| c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

impl Ferry {
    fn ask_photos(&mut self) {
        self.photos.asked = true;
        self.photos.problem.clear();
        self.photos.waiting = Some(self.agents.ask_phone(json!({"op": "photos", "offset": self.photos.next, "album": self.photos.album})));
    }

    fn take_photos(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.photos.waiting else { return };
        let reply = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return ctx.request_repaint_after(std::time::Duration::from_millis(200)),
            Err(mpsc::TryRecvError::Disconnected) => json!({"ok": false, "error": "The phone is not connected."}),
        };
        self.photos.waiting = None;
        if reply["ok"] != true {
            let why = reply["error"].as_str().unwrap_or("The phone did not send photos.");
            self.photos.problem = if why.starts_with("unknown command") { "Update Ferry on your phone to see photos.".into() } else { why.into() };
            return;
        }
        let page = &reply["result"];
        for p in page["items"].as_array().into_iter().flatten() {
            let Some(bytes) = p["thumb"].as_str().and_then(unbase64) else { continue };
            let Ok(img) = image::load_from_memory(&bytes) else { continue };
            let rgba = img.to_rgba8();
            let colour = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
            let id = p["id"].as_i64().unwrap_or(0);
            let texture = ctx.load_texture(format!("photo{id}"), colour, egui::TextureOptions::LINEAR);
            self.photos.items.push((id, p["name"].as_str().unwrap_or("").into(), texture));
        }
        self.photos.next = page["next"].as_i64().unwrap_or(0);
        self.photos.more = page["more"] == true;
    }

    /// A photo leaves the page only when the phone says it is gone.
    fn take_deleted(&mut self, ctx: &egui::Context) {
        let mut waiting = std::mem::take(&mut self.photos.deleting);
        waiting.retain(|(id, rx)| match rx.try_recv() {
            Ok(reply) if reply["ok"] == true => {
                self.photos.items.retain(|(i, ..)| i != id);
                self.photos.next = (self.photos.next - 1).max(0);
                false
            }
            Ok(reply) => {
                let why = reply["error"].as_str().unwrap_or("The phone did not delete it.");
                self.photos.problem = if why.starts_with("unknown command") { "Update Ferry on your phone to delete photos.".into() } else { why.into() };
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.photos.problem = "The phone is not connected, so nothing more was deleted.".into();
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
        });
        let mut problem = None;
        self.photos.saving.retain(|rx| match rx.try_recv() {
            Ok(reply) => {
                if reply["ok"] != true {
                    problem = Some(reply["error"].as_str().unwrap_or("The phone did not send it.").to_string());
                }
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                problem = Some("The phone is not connected.".into());
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
        });
        if let Some(why) = problem {
            self.photos.problem = why;
        }
        if !waiting.is_empty() || !self.photos.saving.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        self.photos.deleting = waiting;
    }

    /// All pictures, then each folder; click one to see only it.
    fn album_row(&mut self, ui: &mut egui::Ui) {
        if let Some(Ok(reply)) = self.photos.albums_waiting.as_ref().map(|rx| rx.try_recv()) {
            self.photos.albums_waiting = None;
            self.photos.albums = reply["result"]["items"].as_array().into_iter().flatten().map(|a| (a["album"].as_str().unwrap_or("").into(), a["name"].as_str().unwrap_or("Other").into(), a["count"].as_u64().unwrap_or(0))).collect();
        }
        if self.photos.albums.is_empty() {
            return;
        }
        let mut chosen = None;
        // The first few as buttons; phones often have dozens of folders, so all of them are in one list.
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(self.photos.album.is_empty(), theme::semi("All", 13.5)).clicked() {
                chosen = Some(String::new());
            }
            for (id, name, n) in self.photos.albums.iter().take(5) {
                if ui.selectable_label(self.photos.album == *id, theme::semi(&format!("{name}  {n}"), 13.5)).clicked() {
                    chosen = Some(id.clone());
                }
            }
            let shown = self.photos.albums.iter().skip(5).find(|a| a.0 == self.photos.album).map_or_else(|| format!("All {} folders", self.photos.albums.len()), |a| a.1.clone());
            egui::ComboBox::from_id_salt("albums").selected_text(shown).height(360.0).show_ui(ui, |ui| {
                for (id, name, n) in &self.photos.albums {
                    if ui.selectable_label(self.photos.album == *id, format!("{name}  {n}")).clicked() {
                        chosen = Some(id.clone());
                    }
                }
            });
        });
        if let Some(album) = chosen.filter(|a| *a != self.photos.album) {
            let albums = std::mem::take(&mut self.photos.albums);
            self.photos = Photos { album, albums, ..Default::default() };
        }
    }

    pub fn photos_page(&mut self, ui: &mut egui::Ui) {
        self.take_photos(&ui.ctx().clone());
        self.take_deleted(&ui.ctx().clone());
        if !self.agents.snapshot().phone_linked {
            self.photos = Photos::default();
            ui.label(theme::muted("Connect your phone to see its photos."));
            return;
        }
        if !self.photos.asked {
            self.ask_photos();
            if self.photos.albums.is_empty() {
                self.photos.albums_waiting = Some(self.agents.ask_phone(json!({"op": "photo_albums"})));
            }
        }
        self.album_row(ui);
        ui.horizontal(|ui| {
            if theme::quiet(ui, "Refresh").clicked() {
                self.photos = Photos::default();
            }
            if self.photos.chosen.is_empty() {
                ui.label(theme::muted("Click photos to choose them."));
                return;
            }
            let n = self.photos.chosen.len();
            if theme::primary(ui, "Save to computer").clicked() {
                for id in std::mem::take(&mut self.photos.chosen) {
                    self.photos.saving.push(self.agents.ask_phone(json!({"op": "photo", "photo": id})));
                }
                self.toast("Saving to Downloads/Ferry…");
            }
            if self.photos.sure {
                let red = egui::Button::new(egui::RichText::new(format!("Delete {n} now")).color(egui::Color32::WHITE).strong()).fill(theme::RED).min_size(vec2(0.0, 38.0));
                if ui.add(red).clicked() {
                    for id in std::mem::take(&mut self.photos.chosen) {
                        self.photos.deleting.push((id, self.agents.ask_phone(json!({"op": "photo_delete", "photo": id}))));
                    }
                    self.photos.sure = false;
                }
                ui.label(theme::muted("They are moved to Android's trash, not erased at once."));
            } else if theme::quiet(ui, "Delete from phone").clicked() {
                self.photos.sure = true;
            }
            if theme::quiet(ui, "Cancel").clicked() {
                self.photos.chosen.clear();
                self.photos.sure = false;
            }
        });
        if !self.photos.problem.is_empty() {
            ui.label(theme::muted(&self.photos.problem));
        }
        let mut clicked = None;
        let mut more = false;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (id, name, texture) in &self.photos.items {
                    let picture = egui::Image::new(texture).fit_to_exact_size(vec2(150.0, 150.0)).corner_radius(10).sense(egui::Sense::click());
                    let resp = ui.add(picture).on_hover_text(name);
                    if self.photos.chosen.contains(id) {
                        ui.painter().rect_stroke(resp.rect, 10.0, egui::Stroke::new(4.0, theme::accent()), egui::StrokeKind::Inside);
                        ui.painter().circle_filled(resp.rect.right_top() + vec2(-16.0, 16.0), 9.0, theme::BLUE);
                    }
                    if resp.clicked() {
                        clicked = Some(*id);
                    }
                }
            });
            if self.photos.waiting.is_some() {
                ui.label(theme::muted("Loading…"));
            } else if self.photos.more {
                more = theme::quiet(ui, "Show more").clicked();
            }
        });
        if let Some(id) = clicked {
            if !self.photos.chosen.remove(&id) {
                self.photos.chosen.insert(id);
            }
            self.photos.sure = false;
        }
        if more {
            self.ask_photos();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_phones_base64() {
        assert_eq!(super::unbase64("RmVycnk=").unwrap(), b"Ferry");
        assert_eq!(super::unbase64("RmVy").unwrap(), b"Fer");
        assert!(super::unbase64("not base64!").is_none());
    }
}
