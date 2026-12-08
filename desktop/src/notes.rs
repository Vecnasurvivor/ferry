//! The phone's notifications, as on the phone: logo and app name on top, the message under it, a divider between each,
//! an arrow to open a long one, and Reply or Dismiss. Replies and dismissals are yours alone; agents cannot send them.

use crate::{ago, theme, theme::*, Ferry};
use eframe::egui::{self, pos2, vec2, FontId, Sense, Stroke};
use ferry::agents::Note;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc,
};

#[derive(Default)]
pub struct NotesView {
    /// App logos, decoded once.
    logos: HashMap<String, egui::TextureHandle>,
    /// Notifications opened with the arrow, by key.
    open: HashSet<String>,
    /// The one you are replying to, and what you typed.
    replying: Option<String>,
    draft: String,
    /// Answers still to come, with what to say when it worked.
    waiting: Vec<(&'static str, mpsc::Receiver<Value>)>,
}

/// What you clicked on one notification this frame.
enum Did {
    Open,
    Reply,
    Send,
    Cancel,
    Dismiss,
}

const TEXT: f32 = 12.5;
/// Lines shown before the arrow is needed.
const ROWS: usize = 2;

/// A small down or up chevron that can be clicked and reached with Tab.
fn arrow(ui: &mut egui::Ui, up: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(22.0, 18.0), Sense::click());
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 6.0, theme::tint(18));
    }
    let (c, h) = (r.center(), if up { -3.0 } else { 3.0 });
    ui.painter().add(egui::Shape::line(vec![pos2(c.x - 4.5, c.y - h / 2.0), pos2(c.x, c.y + h / 2.0), pos2(c.x + 4.5, c.y - h / 2.0)], Stroke::new(1.6, ink2())));
    resp.on_hover_text(if up { "Show less" } else { "Show all" }).clicked()
}

fn action(ui: &mut egui::Ui, text: &str) -> bool {
    ui.add(egui::Button::new(theme::semi(text, 12.5).color(theme::accent())).frame_when_inactive(false)).clicked()
}

fn one_note(ui: &mut egui::Ui, n: &Note, logo: Option<&egui::TextureHandle>, view: &mut NotesView) -> Option<Did> {
    let mut did = None;
    let open = view.open.contains(&n.key);
    ui.spacing_mut().item_spacing.y = 3.0;
    // Is there more than fits closed? Measured, so the arrow only appears when it opens something.
    let width = ui.available_width();
    let mut short = egui::text::LayoutJob::simple(n.text.clone(), FontId::proportional(TEXT), ink3(), width);
    short.wrap.max_rows = ROWS;
    let long = ui.painter().layout_job(short.clone()).elided;
    ui.horizontal(|ui| {
        match logo {
            Some(t) => {
                ui.add(egui::Image::new(t).fit_to_exact_size(vec2(16.0, 16.0)).corner_radius(4));
            }
            None => {
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                ui.painter().rect_filled(r, 4.0, theme::selected());
                let letter = n.app.chars().next().unwrap_or('?').to_uppercase().to_string();
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, letter, FontId::proportional(10.0), theme::accent());
            }
        }
        ui.label(theme::bold(&n.app, 11.5).color(ink2()));
        if n.at > 0 {
            ui.label(theme::muted(&ago(n.at)).size(11.0));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if (long || open) && arrow(ui, open) {
                did = Some(Did::Open);
            }
        });
    });
    if !n.title.is_empty() {
        let title = egui::Label::new(theme::semi(&n.title, 13.5).color(ink()));
        ui.add(if open { title.wrap() } else { title.truncate() });
    }
    if !n.text.is_empty() {
        if open {
            ui.add(egui::Label::new(theme::muted(&n.text).size(TEXT)).wrap());
        } else {
            ui.label(short);
        }
    }
    // The buttons line up with the text above them.
    ui.spacing_mut().button_padding = vec2(0.0, 3.0);
    ui.spacing_mut().item_spacing.x = 18.0;
    if view.replying.as_ref() == Some(&n.key) {
        let field = ui.add(egui::TextEdit::singleline(&mut view.draft).hint_text("Reply").desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 6)));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            did = Some(Did::Cancel);
        }
        ui.horizontal(|ui| {
            if (action(ui, "Send") || enter) && !view.draft.trim().is_empty() {
                did = Some(Did::Send);
            }
            if action(ui, "Cancel") {
                did = Some(Did::Cancel);
            }
        });
        if !field.has_focus() && !field.lost_focus() && ui.memory(|m| m.focused().is_none()) {
            field.request_focus();
        }
    } else {
        ui.horizontal(|ui| {
            if n.reply && action(ui, "Reply") {
                did = Some(Did::Reply);
            }
            if action(ui, "Dismiss") {
                did = Some(Did::Dismiss);
            }
        });
    }
    did
}

impl Ferry {
    /// An app's logo, decoded once and kept.
    fn app_logo(&mut self, ctx: &egui::Context, app: &str, icon: &str) -> Option<egui::TextureHandle> {
        if let Some(t) = self.notes.logos.get(app) {
            return Some(t.clone());
        }
        let img = image::load_from_memory(&crate::photos::unbase64(icon).filter(|b| !b.is_empty())?).ok()?.to_rgba8();
        let colour = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
        let texture = ctx.load_texture(format!("logo {app}"), colour, egui::TextureOptions::LINEAR);
        self.notes.logos.insert(app.to_string(), texture.clone());
        Some(texture)
    }

    /// What the phone said about replies and dismissals.
    fn note_answers(&mut self) {
        let mut said = None;
        self.notes.waiting.retain(|(worked, rx)| match rx.try_recv() {
            Ok(reply) => {
                said = Some(if reply["ok"] == true { worked.to_string() } else { reply["error"].as_str().unwrap_or("The phone could not do that.").to_string() });
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                said = Some("The phone is not connected.".into());
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
        });
        if let Some(s) = said {
            if !s.is_empty() {
                self.toast(s);
            }
        }
    }

    pub fn notes_list(&mut self, ui: &mut egui::Ui, notes: &[Note]) {
        self.note_answers();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for n in notes {
                let logo = self.app_logo(ui.ctx(), &n.app, &n.icon);
                // The same space above and below every divider.
                ui.add_space(9.0);
                let did = ui.push_id(&n.key, |ui| one_note(ui, n, logo.as_ref(), &mut self.notes)).inner;
                ui.add_space(9.0);
                let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().rect_filled(line, 0.0, theme::hairline());
                match did {
                    Some(Did::Open) => {
                        if !self.notes.open.remove(&n.key) {
                            self.notes.open.insert(n.key.clone());
                        }
                    }
                    Some(Did::Reply) => {
                        self.notes.replying = Some(n.key.clone());
                        self.notes.draft.clear();
                        ui.memory_mut(|m| {
                            if let Some(id) = m.focused() {
                                m.surrender_focus(id);
                            }
                        });
                    }
                    Some(Did::Send) => {
                        let answer = self.agents.ask_phone(json!({"op": "note_reply", "key": n.key, "text": self.notes.draft.trim()}));
                        self.notes.waiting.push(("Reply sent", answer));
                        self.notes.replying = None;
                        self.notes.draft.clear();
                    }
                    Some(Did::Cancel) => self.notes.replying = None,
                    Some(Did::Dismiss) => {
                        let answer = self.agents.ask_phone(json!({"op": "note_dismiss", "key": n.key}));
                        self.notes.waiting.push(("", answer));
                    }
                    None => {}
                }
            }
        });
    }
}
