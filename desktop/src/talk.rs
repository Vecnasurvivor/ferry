//! Your phone's texts and calls on this computer: read and send texts, see your calls, call back, and answer or decline
//! a ringing call. The call's sound stays on the phone.

use crate::{theme, theme::*, Ferry};
use crate::icons::{self, Icon};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke};
use serde_json::{json, Value};
use std::{sync::mpsc, time::Instant};

#[derive(Default)]
pub struct Talk {
    threads: Vec<Value>,
    threads_wait: Option<mpsc::Receiver<Value>>,
    /// The conversation shown: thread number (0 for a new text), number, name.
    open: Option<(i64, String, String)>,
    messages: Vec<Value>,
    messages_wait: Option<mpsc::Receiver<Value>>,
    draft: String,
    /// A new text: whom to.
    new_to: String,
    calls: Vec<Value>,
    calls_wait: Option<mpsc::Receiver<Value>>,
    dial: String,
    /// Sends, calls and hang-ups still to answer.
    doing: Vec<mpsc::Receiver<Value>>,
    /// Look again shortly after sending, so the text shows under Sent.
    refresh_at: Option<Instant>,
    problem: String,
    /// The call state last seen, so a ringing call is announced once.
    rang: Option<String>,
    /// Each list is asked for once on its own; Refresh asks again. An empty answer is an answer.
    threads_asked: bool,
    calls_asked: bool,
    search: String,
    /// Where the call's sound is, in words, written by the Bluetooth thread; and the phone's address on this computer.
    sound: std::sync::Arc<std::sync::Mutex<Sound>>,
    /// The notification count when the texts were last read: a new one (a text arriving) reads them again.
    seen_notes: u64,
}

#[derive(Default, Clone)]
pub struct Sound {
    pub said: String,
    /// The phone has never been paired with this computer: one Pair, confirmed on both screens, fixes that for good.
    pub unpaired: bool,
    /// The phone as this computer's Bluetooth knows it, while it carries a call.
    pub device: String,
    pub busy: bool,
}

/// Runs `bluetoothctl` with these words and gives back what it printed.
fn bluetoothctl(args: &[&str]) -> String {
    std::process::Command::new("bluetoothctl").args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// Brings the call's sound to this computer: both Bluetooths on, then this computer connects to the paired phone, as a
/// car kit does. With `pair`, it first starts the one-time pairing. Runs on its own thread; it writes what happened in `sound`.
fn sound_here(agents: ferry::agents::AgentHub, sound: std::sync::Arc<std::sync::Mutex<Sound>>, pair: bool) {
    let say = |said: &str, unpaired: bool, device: &str| *sound.lock().unwrap() = Sound { said: said.into(), unpaired, device: device.into(), busy: false };
    sound.lock().unwrap().busy = true;
    if !cfg!(target_os = "linux") {
        return say("Call sound on the computer works on Linux only for now: it stays on the phone.", false, "");
    }
    bluetoothctl(&["power", "on"]);
    let me = bluetoothctl(&["show"]).split_whitespace().nth(1).unwrap_or("").to_string();
    if me.len() != 17 {
        return say("This computer has no Bluetooth: the sound stays on the phone.", false, "");
    }
    if pair {
        bluetoothctl(&["pairable", "on"]);
        bluetoothctl(&["discoverable", "on"]);
    }
    let reply = agents.ask_phone(json!({"op": "bluetooth", "computer": me, "pair": pair})).recv_timeout(std::time::Duration::from_secs(10)).unwrap_or_default();
    if reply["ok"] != true {
        return say(&format!("Sound stays on the phone: {}", reply["error"].as_str().unwrap_or("the phone did not answer.")), false, "");
    }
    let r = &reply["result"];
    if r["paired"] != true {
        return say(if pair { "Confirm the same code on the phone and on this computer. Ferry connects them by itself after that." } else { "Sound stays on the phone. Pair them once to have it here." }, !pair, "");
    }
    if pair {
        return say("Paired. During calls Ferry brings the sound to this computer by itself.", false, "");
    }
    let name = r["name"].as_str().unwrap_or("");
    let device = bluetoothctl(&["devices", "Paired"]).lines().find(|l| l.ends_with(name) && !name.is_empty()).and_then(|l| l.split_whitespace().nth(1)).unwrap_or("").to_string();
    if device.is_empty() {
        return say("Sound stays on the phone: this computer has forgotten the pairing. Pair them again.", true, "");
    }
    if bluetoothctl(&["connect", &device]).contains("successful") {
        say("Sound on this computer (Bluetooth). Speak into this computer's mic.", false, &device)
    } else {
        say("Sound stays on the phone: it is out of Bluetooth reach (about 10 m).", false, "")
    }
}

/// The phone's answer, or None while it is still coming. A dead link counts as an answer.
fn take(rx: &mut Option<mpsc::Receiver<Value>>) -> Option<Value> {
    let got = match rx.as_ref()?.try_recv() {
        Ok(v) => v,
        Err(mpsc::TryRecvError::Empty) => return None,
        Err(mpsc::TryRecvError::Disconnected) => json!({"ok": false, "error": "The phone is not connected."}),
    };
    *rx = None;
    Some(got)
}

/// The phone's list, or why not.
fn items(reply: Value, problem: &mut String) -> Vec<Value> {
    if reply["ok"] != true {
        let why = reply["error"].as_str().unwrap_or("The phone did not answer.");
        *problem = if why.starts_with("unknown command") { "Update Ferry on your phone for texts and calls.".into() } else { why.into() };
        return vec![];
    }
    reply["result"]["items"].as_array().cloned().unwrap_or_default()
}

/// "Sam", or the number when there is no name.
fn who(v: &Value, number_key: &str) -> String {
    let name = v["name"].as_str().unwrap_or("");
    if name.is_empty() { v[number_key].as_str().unwrap_or("Unknown").to_string() } else { name.to_string() }
}


fn coloured(text: &str, fill: egui::Color32) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(text).color(egui::Color32::WHITE).strong()).fill(fill).min_size(vec2(110.0, 38.0))
}

/// A round initial in a colour of its own, the same for the same name every time.
fn avatar(p: &egui::Painter, c: egui::Pos2, r: f32, name: &str) {
    let hues = [Color32::from_rgb(0x0A, 0x63, 0xE8), Color32::from_rgb(0x12, 0x8A, 0x5F), Color32::from_rgb(0x8E, 0x44, 0xD8), Color32::from_rgb(0xE0, 0x6C, 0x1A), Color32::from_rgb(0xD0, 0x3A, 0x6E), Color32::from_rgb(0x1C, 0x8F, 0xA8)];
    let h = name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    p.circle_filled(c, r, hues[h as usize % hues.len()]);
    let letter = name.chars().find(|c| c.is_alphanumeric()).map_or("#".to_string(), |c| if c.is_ascii_digit() { "#".into() } else { c.to_uppercase().to_string() });
    p.text(c, Align2::CENTER_CENTER, letter, FontId::proportional(r * 0.9), Color32::WHITE);
}

/// One line of text cut with "…" to fit.
fn clipped(ui: &egui::Ui, text: &str, size: f32, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.replace('\n', " "), FontId::proportional(size), color);
    job.wrap = egui::text::TextWrapping { max_width: width.max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

fn round_button(ui: &mut egui::Ui, icon: Icon, fill: Color32, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
    ui.painter().circle_filled(r.center(), 19.0, if resp.hovered() { fill.gamma_multiply(0.85) } else { fill });
    icons::paint(ui.painter(), r.center(), 18.0, icon, Color32::WHITE);
    resp.on_hover_text(tip)
}

fn icon_button(ui: &mut egui::Ui, icon: Icon, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
    if resp.hovered() {
        ui.painter().circle_filled(r.center(), 17.0, theme::tint(18));
    }
    icons::paint(ui.painter(), r.center(), 20.0, icon, ink2());
    resp.on_hover_text(tip)
}

fn search_box(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) {
    egui::Frame::new().fill(theme::tint(10)).stroke(Stroke::new(1.0, theme::hairline())).corner_radius(19).inner_margin(egui::Margin { left: 12, right: 12, top: 8, bottom: 8 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), r.center(), 16.0, Icon::Search, ink3());
            ui.add(egui::TextEdit::singleline(text).frame(egui::Frame::NONE).hint_text(hint).desired_width(width - 60.0));
        });
    });
}

/// A conversation in the list: picture, name, time, the last text, and how many are unread.
fn thread_row(ui: &mut egui::Ui, th: &Value, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(r, 14.0, theme::selected());
    } else if resp.hovered() {
        p.rect_filled(r, 14.0, theme::tint(10));
    }
    let name = who(th, "address");
    avatar(p, pos2(r.left() + 32.0, r.center().y), 22.0, &name);
    let unread = th["unread"].as_u64().unwrap_or(0);
    let time = if th["day"].as_str() == Some("Today") { th["clock"].as_str().unwrap_or("") } else { th["day"].as_str().unwrap_or("") };
    let time = clipped(ui, time, 11.5, if unread > 0 { BLUE } else { ink3() }, 90.0);
    let left = r.left() + 64.0;
    p.galley(pos2(r.right() - 12.0 - time.size().x, r.top() + 15.0), time.clone(), ink3());
    let name_g = clipped(ui, &name, 15.0, ink(), r.right() - left - time.size().x - 24.0);
    p.galley(pos2(left, r.top() + 12.0), name_g, ink());
    let mut text = th["text"].as_str().unwrap_or("").to_string();
    if th["mine"] == true {
        text = format!("You: {text}");
    }
    let badge = if unread > 0 { 30.0 } else { 0.0 };
    p.galley(pos2(left, r.top() + 36.0), clipped(ui, &text, 13.0, if unread > 0 { ink2() } else { ink3() }, r.right() - left - 14.0 - badge), ink3());
    if unread > 0 {
        let c = pos2(r.right() - 22.0, r.top() + 44.0);
        p.circle_filled(c, 10.0, BLUE);
        p.text(c, Align2::CENTER_CENTER, unread.min(99).to_string(), FontId::proportional(11.0), Color32::WHITE);
    }
    resp
}

fn day_pill(ui: &mut egui::Ui, day: &str) {
    ui.vertical_centered(|ui| {
        egui::Frame::new().fill(theme::tint(12)).corner_radius(10).inner_margin(egui::Margin::symmetric(10, 3)).show(ui, |ui| {
            ui.label(theme::semi(day, 11.5).color(ink3()));
        });
    });
}

/// One text: blue on the right for yours, grey on the left for theirs; the time under the last of a run.
fn bubble(ui: &mut egui::Ui, m: &Value, width: f32, last: bool) {
    let mine = m["mine"] == true;
    let wrap = (width * 0.68).min(460.0);
    let galley = ui.painter().layout(m["text"].as_str().unwrap_or("").to_string(), FontId::proportional(14.5), if mine { Color32::WHITE } else { ink() }, wrap);
    let size = galley.size() + vec2(26.0, 16.0);
    let (row, _) = ui.allocate_exact_size(vec2(width, size.y), Sense::hover());
    let r = if mine { Rect::from_min_size(pos2(row.right() - size.x - 4.0, row.top()), size) } else { Rect::from_min_size(pos2(row.left() + 4.0, row.top()), size) };
    let tail = if last { 5 } else { 16 };
    let corners = if mine { egui::CornerRadius { nw: 16, ne: 16, sw: 16, se: tail } } else { egui::CornerRadius { nw: 16, ne: 16, sw: tail, se: 16 } };
    let failed = m["state"].as_str() == Some("failed");
    ui.painter().rect_filled(r, corners, if failed { RED.gamma_multiply(0.8) } else if mine { BLUE } else { theme::tint(16) });
    ui.painter().galley(r.min + vec2(13.0, 8.0), galley, ink());
    if last || failed {
        let state = match m["state"].as_str() {
            Some("failed") => " · Not sent",
            Some("sending") => " · Sending…",
            _ => "",
        };
        let note = format!("{}{state}", m["clock"].as_str().unwrap_or(""));
        let (row, _) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
        let (pos, align) = if mine { (pos2(row.right() - 8.0, row.center().y), Align2::RIGHT_CENTER) } else { (pos2(row.left() + 8.0, row.center().y), Align2::LEFT_CENTER) };
        ui.painter().text(pos, align, note, FontId::proportional(11.0), if failed { RED } else { ink3() });
    }
}

/// A call in the list: picture, name, which way it went, when, how long; a call-back button on hover. Returns the number to call.
fn call_row(ui: &mut egui::Ui, c: &Value) -> Option<String> {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, 14.0, theme::tint(10));
    }
    let name = who(c, "number");
    avatar(p, pos2(r.left() + 30.0, r.center().y), 20.0, &name);
    let kind = c["kind"].as_str().unwrap_or("");
    let missed = kind == "missed";
    let left = r.left() + 60.0;
    p.galley(pos2(left, r.top() + 11.0), clipped(ui, &name, 15.0, if missed { RED } else { ink() }, r.width() - 200.0), ink());
    let (arrow, word) = match kind {
        "in" => ("↙", "Incoming"),
        "out" => ("↗", "Outgoing"),
        "missed" => ("↙", "Missed"),
        "declined" => ("↙", "Declined"),
        "blocked" => ("⊘", "Blocked"),
        _ => ("", "Call"),
    };
    let secs = c["secs"].as_u64().unwrap_or(0);
    let length = if secs > 0 { format!(" · {}:{:02}", secs / 60, secs % 60) } else { String::new() };
    let day = c["day"].as_str().unwrap_or("");
    let line = format!("{arrow} {word} · {}{}{length}", if day == "Today" { "" } else { day }, if day == "Today" { c["clock"].as_str().unwrap_or("").to_string() } else { format!(" {}", c["clock"].as_str().unwrap_or("")) });
    p.galley(pos2(left, r.top() + 33.0), clipped(ui, &line, 12.5, if missed { RED } else { ink3() }, r.width() - 200.0), ink3());
    let number = c["number"].as_str().unwrap_or("");
    if number.is_empty() {
        return None;
    }
    let b = Rect::from_center_size(pos2(r.right() - 30.0, r.center().y), vec2(38.0, 38.0));
    let button = ui.interact(b, ui.scope_id().with(("callback", c["at"].as_u64(), number)), Sense::click());
    if resp.hovered() || button.hovered() {
        ui.painter().circle_filled(b.center(), 19.0, if button.hovered() { GREEN } else { GREEN.gamma_multiply(0.85) });
        icons::paint(ui.painter(), b.center(), 18.0, Icon::Handset, Color32::WHITE);
    }
    button.on_hover_text("Call back").clicked().then(|| number.to_string())
}

impl Ferry {
    fn talk_answers(&mut self, ctx: &egui::Context) {
        let t = &mut self.talk;
        if let Some(r) = take(&mut t.threads_wait) {
            t.threads = items(r, &mut t.problem);
        }
        if let Some(r) = take(&mut t.messages_wait) {
            t.messages = items(r, &mut t.problem);
        }
        if let Some(r) = take(&mut t.calls_wait) {
            t.calls = items(r, &mut t.problem);
        }
        let mut problem = None;
        t.doing.retain(|rx| match rx.try_recv() {
            Ok(r) => {
                if r["ok"] != true {
                    problem = Some(r["error"].as_str().unwrap_or("The phone said no.").to_string());
                }
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => false,
            Err(mpsc::TryRecvError::Empty) => true,
        });
        if let Some(p) = problem {
            t.problem = p;
        }
        if t.threads_wait.is_some() || t.messages_wait.is_some() || t.calls_wait.is_some() || !t.doing.is_empty() || t.refresh_at.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    fn ask_threads(&mut self) {
        self.talk.problem.clear();
        self.talk.threads_wait = Some(self.agents.ask_phone(json!({"op": "sms_threads"})));
    }

    fn ask_messages(&mut self) {
        if let Some((thread, number, _)) = &self.talk.open {
            if *thread > 0 || !number.is_empty() {
                self.talk.messages_wait = Some(self.agents.ask_phone(json!({"op": "sms_thread", "thread": thread, "address": number})));
            }
        }
    }

    fn dial(&mut self, number: String, name: &str) {
        self.talk.doing.push(self.agents.ask_phone(json!({"op": "call_dial", "address": number})));
        self.toast(format!("Calling {}. Talk on the phone.", if name.is_empty() { &number } else { name }));
    }

    pub fn messages_page(&mut self, ui: &mut egui::Ui) {
        self.talk_answers(ui.ctx());
        if !self.agents.snapshot().phone_linked {
            self.talk = Talk::default();
            ui.label(theme::muted("Connect your phone to see its texts."));
            return;
        }
        let notes = self.agents.snapshot().note_count;
        if !self.talk.threads_asked || (notes != self.talk.seen_notes && self.talk.threads_wait.is_none()) {
            self.talk.threads_asked = true;
            self.talk.seen_notes = notes;
            self.ask_threads();
            self.ask_messages();
        }
        if self.talk.refresh_at.is_some_and(|t| t.elapsed().as_millis() > 1500) {
            self.talk.refresh_at = None;
            self.ask_threads();
            self.ask_messages();
        }
        ui.add_space(10.0);
        let area = ui.available_rect_before_wrap();
        let list = Rect::from_min_size(area.min, vec2(330.0_f32.min(area.width() * 0.42), area.height()));
        let chat = Rect::from_min_max(pos2(list.right() + 16.0, area.top()), area.max);
        ui.allocate_rect(area, Sense::hover());
        let mut open = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            ui.horizontal(|ui| {
                search_box(ui, &mut self.talk.search, "Search texts", list.width() - 52.0);
                if round_button(ui, Icon::Plus, BLUE, "New text").clicked() {
                    open = Some((0, String::new(), String::new()));
                }
            });
            ui.add_space(8.0);
            let find = self.talk.search.to_lowercase();
            egui::ScrollArea::vertical().id_salt("threads").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for th in self.talk.threads.iter().filter(|t| find.is_empty() || [who(t, "address"), t["address"].as_str().unwrap_or("").into(), t["text"].as_str().unwrap_or("").into()].iter().any(|f| f.to_lowercase().contains(&find))) {
                    let id = th["thread"].as_i64().unwrap_or(0);
                    let on = self.talk.open.as_ref().is_some_and(|o| o.0 == id);
                    if thread_row(ui, th, on).clicked() {
                        open = Some((id, th["address"].as_str().unwrap_or("").to_string(), who(th, "address")));
                    }
                }
                if self.talk.threads_wait.is_some() && self.talk.threads.is_empty() {
                    ui.label(theme::muted("Loading your texts…"));
                } else if self.talk.threads.is_empty() && self.talk.problem.is_empty() {
                    ui.label(theme::muted("No texts on this phone."));
                }
                if !self.talk.problem.is_empty() {
                    ui.label(theme::muted(&self.talk.problem).color(RED));
                }
            });
        });
        ui.painter().rect_filled(chat, 18.0, theme::sheen(140));
        ui.painter().rect_stroke(chat, 18.0, Stroke::new(1.0, theme::hairline()), egui::StrokeKind::Inside);
        ui.scope_builder(egui::UiBuilder::new().max_rect(chat.shrink2(vec2(18.0, 14.0))), |ui| self.conversation(ui));
        if let Some(o) = open {
            self.talk.messages.clear();
            self.talk.new_to.clear();
            self.talk.draft.clear();
            self.talk.open = Some(o);
            self.ask_messages();
        }
    }

    /// The open conversation: who on top, bubbles by day, and a box to answer at the bottom.
    fn conversation(&mut self, ui: &mut egui::Ui) {
        let Some((thread, number, name)) = self.talk.open.clone() else {
            let c = ui.max_rect().center();
            icons::paint(ui.painter(), c - vec2(0.0, 26.0), 40.0, Icon::Send, theme::tint(70));
            ui.painter().text(c + vec2(0.0, 18.0), Align2::CENTER_CENTER, "Pick a conversation, or press + for a new text", FontId::proportional(14.0), ink3());
            return;
        };
        // Who: a name and a Call button, or a box for the number of a new text.
        let to = ui.horizontal(|ui| {
            ui.set_min_height(48.0);
            if thread == 0 && number.is_empty() {
                ui.label(theme::semi("To", 15.0).color(ink3()));
                let field = ui.add(egui::TextEdit::singleline(&mut self.talk.new_to).hint_text("Phone number").font(FontId::proportional(16.0)).desired_width(260.0));
                if self.talk.new_to.is_empty() && !field.has_focus() && ui.memory(|m| m.focused().is_none()) {
                    field.request_focus();
                }
                return self.talk.new_to.clone();
            }
            let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            avatar(ui.painter(), r.center(), 20.0, &name);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(theme::bold(&name, 16.5).color(ink()));
                ui.label(theme::muted(if name != number { &number } else { "Text message" }).size(12.5));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if round_button(ui, Icon::Handset, GREEN, "Call").clicked() {
                    self.dial(number.clone(), &name);
                }
            });
            number.clone()
        }).inner;
        let line = ui.cursor().top() + 4.0;
        ui.painter().hline(ui.max_rect().x_range(), line, Stroke::new(1.0, theme::hairline()));
        ui.add_space(10.0);
        // The bubbles, oldest at the top, with the day above each new day.
        let width = ui.available_width();
        egui::ScrollArea::vertical().id_salt(("messages", thread)).auto_shrink([false, false]).max_height((ui.available_height() - 70.0).max(80.0)).stick_to_bottom(true).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let list: Vec<&Value> = self.talk.messages.iter().rev().collect();
            for (i, m) in list.iter().enumerate() {
                let day = m["day"].as_str().unwrap_or("");
                if i == 0 || list[i - 1]["day"].as_str() != Some(day) {
                    ui.add_space(10.0);
                    day_pill(ui, day);
                    ui.add_space(6.0);
                }
                // The time shows under the last of a run from one side, a few minutes apart at most.
                let last = list.get(i + 1).is_none_or(|n| n["mine"] != m["mine"] || n["at"].as_u64().unwrap_or(0).saturating_sub(m["at"].as_u64().unwrap_or(0)) > 300_000);
                bubble(ui, m, width, last);
                if last {
                    ui.add_space(6.0);
                }
            }
            if self.talk.messages_wait.is_some() && self.talk.messages.is_empty() {
                ui.label(theme::muted("Loading…"));
            }
        });
        // The answer box: a rounded field and a round blue send button. Enter sends, Shift+Enter makes a new line.
        ui.add_space(8.0);
        let mut send = false;
        egui::Frame::new().fill(theme::tint(10)).stroke(Stroke::new(1.0, theme::hairline())).corner_radius(22).inner_margin(egui::Margin { left: 16, right: 6, top: 6, bottom: 6 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                let field = ui.add(egui::TextEdit::multiline(&mut self.talk.draft).frame(egui::Frame::NONE).hint_text("Text message").font(FontId::proportional(15.0)).desired_rows(1).desired_width(ui.available_width() - 48.0));
                let enter = field.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                let ready = !self.talk.draft.trim().is_empty();
                send = round_button(ui, Icon::Send, if ready { BLUE } else { theme::tint(60) }, "Send").clicked() || enter;
            });
        });
        let text = self.talk.draft.trim().to_string();
        if send && !text.is_empty() && !to.trim().is_empty() {
            self.talk.doing.push(self.agents.ask_phone(json!({"op": "sms_send", "address": to.trim(), "text": text})));
            self.talk.draft.clear();
            self.talk.refresh_at = Some(Instant::now());
            if thread == 0 {
                self.talk.open = Some((0, to.trim().to_string(), to.trim().to_string())); // by number until the phone lists it
            }
        } else if send {
            self.talk.draft = text; // only the Enter went in
        }
    }

    pub fn calls_page(&mut self, ui: &mut egui::Ui) {
        self.talk_answers(ui.ctx());
        if !self.agents.snapshot().phone_linked {
            self.talk = Talk::default();
            ui.label(theme::muted("Connect your phone to see its calls."));
            return;
        }
        if !self.talk.calls_asked {
            self.talk.calls_asked = true;
            self.talk.problem.clear();
            self.talk.calls_wait = Some(self.agents.ask_phone(json!({"op": "calls"})));
        }
        ui.add_space(10.0);
        let area = ui.available_rect_before_wrap();
        let pad = Rect::from_min_max(pos2(area.right() - 300.0, area.top()), area.max);
        let list = Rect::from_min_max(area.min, pos2(pad.left() - 16.0, area.bottom()));
        ui.allocate_rect(area, Sense::hover());
        let mut dial = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            search_box(ui, &mut self.talk.search, "Search calls", list.width().min(420.0));
            ui.add_space(8.0);
            let find = self.talk.search.to_lowercase();
            egui::ScrollArea::vertical().id_salt("calls").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for c in self.talk.calls.iter().filter(|c| find.is_empty() || who(c, "number").to_lowercase().contains(&find) || c["number"].as_str().unwrap_or("").contains(&find)) {
                    if let Some(n) = call_row(ui, c) {
                        dial = Some((n, c["name"].as_str().unwrap_or("").to_string()));
                    }
                }
                if self.talk.calls_wait.is_some() && self.talk.calls.is_empty() {
                    ui.label(theme::muted("Loading your calls…"));
                }
                if !self.talk.problem.is_empty() {
                    ui.label(theme::muted(&self.talk.problem).color(RED));
                }
            });
        });
        // The dial pad.
        ui.painter().rect_filled(pad, 18.0, theme::sheen(140));
        ui.painter().rect_stroke(pad, 18.0, Stroke::new(1.0, theme::hairline()), egui::StrokeKind::Inside);
        ui.scope_builder(egui::UiBuilder::new().max_rect(pad.shrink(20.0)), |ui| {
            ui.vertical_centered(|ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.talk.dial).frame(egui::Frame::NONE).hint_text("Number").font(FontId::proportional(26.0)).align(egui::Align2::CENTER_CENTER).desired_width(210.0));
                    if !self.talk.dial.is_empty() && icon_button(ui, Icon::Backspace, "Delete").clicked() {
                        self.talk.dial.pop();
                    }
                });
                ui.add_space(14.0);
                let keys = [("1", ""), ("2", "ABC"), ("3", "DEF"), ("4", "GHI"), ("5", "JKL"), ("6", "MNO"), ("7", "PQRS"), ("8", "TUV"), ("9", "WXYZ"), ("*", ""), ("0", "+"), ("#", "")];
                egui::Grid::new("pad").spacing(vec2(18.0, 12.0)).show(ui, |ui| {
                    for (i, (k, letters)) in keys.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::click());
                        let p = ui.painter();
                        p.circle_filled(r.center(), 32.0, if resp.is_pointer_button_down_on() { theme::tint(40) } else if resp.hovered() { theme::tint(22) } else { theme::tint(12) });
                        p.text(r.center() - vec2(0.0, if letters.is_empty() { 0.0 } else { 6.0 }), Align2::CENTER_CENTER, *k, FontId::proportional(24.0), ink());
                        p.text(r.center() + vec2(0.0, 15.0), Align2::CENTER_CENTER, *letters, FontId::proportional(9.5), ink3());
                        if resp.clicked() {
                            self.talk.dial.push_str(k);
                        }
                        // Holding 0 gives +, as on a phone.
                        if *k == "0" && resp.long_touched() {
                            self.talk.dial.pop();
                            self.talk.dial.push('+');
                        }
                        if i % 3 == 2 {
                            ui.end_row();
                        }
                    }
                });
                ui.add_space(16.0);
                let (r, resp) = ui.allocate_exact_size(vec2(66.0, 66.0), Sense::click());
                let ready = !self.talk.dial.trim().is_empty();
                ui.painter().circle_filled(r.center(), 33.0, if ready { GREEN } else { theme::tint(40) });
                icons::paint(ui.painter(), r.center(), 28.0, Icon::Handset, Color32::WHITE);
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter)) && ui.memory(|m| m.focused().is_some()) && ready;
                if (resp.on_hover_text("Call").clicked() || enter) && ready {
                    dial = Some((self.talk.dial.trim().to_string(), String::new()));
                }
                ui.add_space(10.0);
                let sound = self.talk.sound.lock().unwrap().clone();
                ui.label(theme::muted(if sound.said.is_empty() { "During a call Ferry brings the sound to this computer by Bluetooth when the phone is near." } else { &sound.said }).size(11.5));
                if !sound.busy && (sound.unpaired || sound.said.is_empty()) && theme::quiet(ui, "Set up call sound on this computer").clicked() {
                    self.sound_here(true);
                }
            });
        });
        if let Some((n, name)) = dial {
            self.dial(n, &name);
        }
    }

    /// A ringing call pops up over every page with Answer and Decline; during a call, Hang up.
    pub fn call_popup(&mut self, ctx: &egui::Context) {
        self.talk_answers(ctx);
        let call = self.agents.snapshot().call;
        // The phone tells each change twice (with and without the number): one alert per state.
        let now = call.as_ref().map(|c| c.0.clone());
        if now != self.talk.rang {
            if let Some((_, number, name)) = call.as_ref().filter(|c| c.0 == "ringing") {
                let _ = std::process::Command::new("notify-send").args(["-a", "Ferry", "-u", "critical", "--", "Your phone is ringing", if name.is_empty() { number } else { name }]).spawn();
            }
            if call.is_none() {
                self.talk.calls_asked = false; // the call log changed: read it again
                // Let go of the phone, or its music would start playing here too.
                let device = std::mem::take(&mut *self.talk.sound.lock().unwrap()).device;
                if !device.is_empty() {
                    std::thread::spawn(move || bluetoothctl(&["disconnect", &device]));
                }
            } else if self.talk.rang.is_none() {
                self.sound_here(false); // a call began: bring its sound here
            }
            self.talk.rang = now;
        }
        let Some((state, number, name)) = call else { return };
        let ringing = state == "ringing";
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("call")).order(egui::Order::Foreground).fixed_pos(egui::pos2(screen.center().x - 184.0, screen.top() + 16.0)).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).corner_radius(16).inner_margin(14).show(ui, |ui| {
                ui.set_width(340.0);
                ui.label(theme::muted(if ringing { "Incoming call" } else { "On a call · talk on the phone" }));
                let label = if !name.is_empty() { name.clone() } else if !number.is_empty() { number.clone() } else { "Unknown number".into() };
                ui.label(theme::bold(&label, 20.0));
                if !name.is_empty() && !number.is_empty() {
                    ui.label(theme::muted(&number));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ringing && ui.add(coloured("Answer", GREEN)).clicked() {
                        self.talk.doing.push(self.agents.ask_phone(json!({"op": "call_answer"})));
                    }
                    if ui.add(coloured(if ringing { "Decline" } else { "Hang up" }, RED)).clicked() {
                        self.talk.doing.push(self.agents.ask_phone(json!({"op": "call_end"})));
                    }
                });
                let sound = self.talk.sound.lock().unwrap().clone();
                ui.add_space(4.0);
                if sound.busy {
                    ui.label(theme::muted("Bringing the sound to this computer…"));
                } else if !sound.said.is_empty() {
                    ui.label(theme::muted(&sound.said));
                }
                if sound.unpaired && !sound.busy && theme::quiet(ui, "Pair once for sound here").clicked() {
                    self.sound_here(true);
                }
                if !self.talk.problem.is_empty() {
                    ui.label(theme::muted(&self.talk.problem));
                }
            });
        });
    }

    /// Starts bringing the call's sound to this computer, unless the phone is far away (reached over the internet).
    fn sound_here(&mut self, pair: bool) {
        if self.hub.as_ref().and_then(|h| h.anywhere_path()).is_some() {
            *self.talk.sound.lock().unwrap() = Sound { said: "You are away from the phone: the call's sound stays on it.".into(), ..Default::default() };
            return;
        }
        let (agents, sound) = (self.agents.clone(), self.talk.sound.clone());
        sound.lock().unwrap().busy = true;
        std::thread::spawn(move || sound_here(agents, sound, pair));
    }
}
