//! The Agent tab's drawing (board: desktop-agents, desktop-workspace): the list of connected agents, the steps, the approval
//! question and the orange outline round what an agent is about to touch. Orange is always the agent; blue is you.

use crate::{
    icons::{self, Icon},
    theme::{self, semi_font, AGENT, GREEN, ink, ink2, ink3, RED},
};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke};
use ferry::agents::{AgentHub, Ask, Preview, Snapshot};
use std::time::Duration;

/// Orange that reads as text: darker on light cards, lighter on dark ones.
fn agent_text() -> Color32 {
    if crate::theme::is_dark() { Color32::from_rgb(0xFF, 0xB2, 0x66) } else { Color32::from_rgb(0xB3, 0x5A, 0x00) }
}

fn card(ui: &egui::Ui, rect: Rect, radius: f32) {
    ui.painter().add(theme::shadow().as_shape(rect, radius));
    ui.painter().rect_filled(rect, radius, crate::theme::sheen(225));
    ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, crate::theme::sheen(230)), egui::StrokeKind::Inside);
}

/// A pill button drawn at `rect`. Returns true when clicked. Colour changes on hover; it never moves.
pub fn button(ui: &egui::Ui, rect: Rect, label: &str, fg: Color32, bg: Color32) -> bool {
    let resp = ui.interact(rect, egui::Id::new(("agent-button", label, rect.min.x as i32, rect.min.y as i32)), Sense::click());
    ui.painter().rect_filled(rect, rect.height() / 2.0, if resp.hovered() { bg.lerp_to_gamma(Color32::WHITE, 0.35) } else { bg });
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, semi_font(13.5), fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn chip(ui: &egui::Ui, right: f32, y: f32, text: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), semi_font(12.5), color);
    let size = galley.size() + vec2(32.0, 10.0);
    let rect = Rect::from_min_size(pos2(right - size.x, y), size);
    ui.painter().rect_filled(rect, size.y / 2.0, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 34));
    ui.painter().circle_filled(pos2(rect.left() + 13.0, rect.center().y), 3.5, color);
    ui.painter().galley(pos2(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0), galley, color);
}

fn tile(ui: &egui::Ui, at: Pos2, size: f32, icon: Icon, color: Color32) {
    let r = Rect::from_min_size(at, vec2(size, size));
    ui.painter().rect_filled(r, size * 0.3, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 34));
    icons::paint(ui.painter(), r.center(), size * 0.5, icon, color);
}

/// Text that wraps inside `width`. Returns how tall it is.
fn wrapped(ui: &egui::Ui, at: Pos2, text: &str, font: FontId, color: Color32, width: f32) -> f32 {
    let galley = ui.painter().layout(text.to_string(), font, color, width);
    let h = galley.size().y;
    ui.painter().galley(at, galley, color);
    h
}

fn shorten(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n).collect::<String>()) }
}

/// The agents, each with its status, what it is doing, and Pause and Stop.
pub fn agents_panel(ui: &egui::Ui, rect: Rect, snap: &Snapshot, hub: &AgentHub) {
    card(ui, rect, 24.0);
    let (x, w) = (rect.left() + 16.0, rect.width() - 32.0);
    ui.painter().text(pos2(x, rect.top() + 24.0), Align2::LEFT_CENTER, "AGENTS", semi_font(11.5), ink3());
    let mut y = rect.top() + 44.0;
    if snap.agents.is_empty() {
        wrapped(ui, pos2(x, y), "No agent is connected yet. Add Ferry to Claude Code or Codex under Connect agents. It shows up here the first time it uses your phone.", FontId::proportional(13.0), ink3(), w);
        return;
    }
    for a in &snap.agents {
        let block = Rect::from_min_size(pos2(x, y), vec2(w, 130.0));
        let working = a.working();
        ui.painter().rect_filled(block, 18.0, crate::theme::sheen(if working { 235 } else { 150 }));
        ui.painter().rect_stroke(block, 18.0, Stroke::new(if working { 1.5 } else { 1.0 }, if working { AGENT.gamma_multiply(0.55) } else { crate::theme::tint(16) }), egui::StrokeKind::Inside);
        tile(ui, block.min + vec2(12.0, 12.0), 40.0, Icon::Terminal, if working { AGENT } else { ink3() });
        ui.painter().text(block.min + vec2(62.0, 22.0), Align2::LEFT_CENTER, &a.name, semi_font(15.0), ink());
        ui.painter().text(block.min + vec2(62.0, 41.0), Align2::LEFT_CENTER, "Through MCP", FontId::proportional(12.0), ink3());
        let (word, color) = if a.stopped { ("Stopped", RED) } else if a.paused { ("Paused", ink3()) } else if working { ("Working", agent_text()) } else { ("Idle", ink3()) };
        chip(ui, block.right() - 12.0, block.top() + 12.0, word, color);
        ui.painter().text(block.min + vec2(14.0, 70.0), Align2::LEFT_CENTER, shorten(&a.task, 34), semi_font(13.5), ink());
        let (b1, b2) = (Rect::from_min_size(block.min + vec2(12.0, 88.0), vec2(block.width() / 2.0 - 16.0, 32.0)), Rect::from_min_size(block.min + vec2(block.width() / 2.0 + 4.0, 88.0), vec2(block.width() / 2.0 - 16.0, 32.0)));
        if a.stopped {
            if button(ui, b1.union(b2), "Resume this agent", Color32::WHITE, GREEN) {
                hub.resume(a.id);
            }
        } else {
            if button(ui, b1, if a.paused { "Resume" } else { "Pause" }, ink2(), crate::theme::tint(14)) {
                hub.pause(a.id, !a.paused);
            }
            if button(ui, b2, "Stop", RED, Color32::from_rgba_unmultiplied(0xD9, 0x2D, 0x20, 30)) {
                hub.stop(a.id);
            }
        }
        y += 142.0;
        if y > rect.bottom() - 140.0 {
            break;
        }
    }
}

/// The approval question. Returns Some(true) for Allow once, Some(false) for Deny.
pub fn ask_card(ui: &egui::Ui, rect: Rect, ask: &Ask) -> Option<bool> {
    card(ui, rect, 20.0);
    ui.painter().rect_stroke(rect, 20.0, Stroke::new(1.5, AGENT.gamma_multiply(0.6)), egui::StrokeKind::Inside);
    let x = rect.left() + 16.0;
    ui.painter().text(pos2(x, rect.top() + 20.0), Align2::LEFT_CENTER, format!("{} asks", ask.agent), semi_font(12.5), agent_text());
    ui.painter().text(pos2(x, rect.top() + 42.0), Align2::LEFT_CENTER, &ask.title, semi_font(16.5), ink());
    let h = wrapped(ui, pos2(x, rect.top() + 62.0), &shorten(&ask.detail, 90), FontId::proportional(13.0), ink2(), rect.width() - 32.0);
    let left = 30u64.saturating_sub(ask.since.elapsed().as_secs());
    ui.painter().text(pos2(x, rect.top() + 70.0 + h + 6.0), Align2::LEFT_CENTER, format!("Denied automatically in 0:{left:02}"), FontId::proportional(12.0), ink3());
    let y = rect.bottom() - 46.0;
    let deny = Rect::from_min_size(pos2(x, y), vec2((rect.width() - 42.0) * 0.4, 36.0));
    let allow = Rect::from_min_size(pos2(deny.right() + 10.0, y), vec2((rect.width() - 42.0) * 0.6, 36.0));
    let mut answer = None;
    if button(ui, deny, "Deny", ink2(), crate::theme::tint(14)) {
        answer = Some(false);
    }
    if button(ui, allow, "Allow once", Color32::WHITE, theme::BLUE) {
        answer = Some(true);
    }
    ui.ctx().request_repaint_after(Duration::from_millis(500));
    answer
}

/// Newest steps first, with the approvals on top.
pub fn steps_panel(ui: &egui::Ui, rect: Rect, snap: &Snapshot, hub: &AgentHub, log: &mut dyn FnMut(String)) {
    card(ui, rect, 24.0);
    let (x, w) = (rect.left() + 16.0, rect.width() - 32.0);
    let mut y = rect.top() + 16.0;
    for ask in &snap.asks {
        let r = Rect::from_min_size(pos2(x, y), vec2(w, 176.0));
        if let Some(allow) = ask_card(ui, r, ask) {
            hub.answer(ask.id, allow);
            log(format!("You {}: {} ({})", if allow { "approved" } else { "denied" }, ask.title, ask.agent));
        }
        y += 188.0;
    }
    ui.painter().text(pos2(x, y + 8.0), Align2::LEFT_CENTER, "STEPS", semi_font(11.5), ink3());
    y += 26.0;
    if snap.steps.is_empty() {
        wrapped(ui, pos2(x, y), "What agents do shows up here, step by step.", FontId::proportional(13.0), ink3(), w);
    }
    for s in snap.steps.iter().rev() {
        if y > rect.bottom() - 48.0 {
            break;
        }
        let color = match s.outcome.as_str() {
            "done" => GREEN,
            "waiting" => AGENT,
            _ => RED,
        };
        tile(ui, pos2(x, y), 32.0, if s.outcome == "done" { Icon::Shield } else { Icon::List }, color);
        ui.painter().text(pos2(x + 44.0, y + 9.0), Align2::LEFT_CENTER, shorten(&s.text, 30), semi_font(13.5), ink());
        let sub = match s.outcome.as_str() {
            "waiting" => "Waiting…".to_string(),
            "done" => s.agent.clone(),
            _ => shorten(&s.detail, 34),
        };
        ui.painter().text(pos2(x + 44.0, y + 26.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.0), if s.outcome == "done" || s.outcome == "waiting" { ink3() } else { RED });
        y += 46.0;
    }
}

/// An orange outline round the thing the agent is about to tap, a pulse where the finger lands, and a name tag.
/// Coordinates are phone pixels; `phone` is where the picture is drawn and `scale` is picture pixels to window points.
pub fn outline(ui: &egui::Ui, phone: Rect, scale: f32, video: (u16, u16), screen: (u16, u16), p: &Preview) {
    let (fx, fy) = (video.0 as f32 / screen.0.max(1) as f32 * scale, video.1 as f32 / screen.1.max(1) as f32 * scale);
    let at = |x: i64, y: i64| pos2(phone.min.x + x as f32 * fx, phone.min.y + y as f32 * fy);
    let centre = at(p.x, p.y);
    let rect = match p.rect {
        Some([l, t, r, b]) => Rect::from_min_max(at(l, t), at(r, b)),
        None => Rect::from_center_size(centre, vec2(56.0, 56.0)),
    }
    .intersect(phone);
    ui.painter().rect_filled(rect, 8.0, AGENT.gamma_multiply(0.16));
    ui.painter().rect_stroke(rect, 8.0, Stroke::new(3.0, AGENT), egui::StrokeKind::Outside);
    let t = ui.input(|i| i.time) as f32;
    let pulse = (t * 2.5).fract();
    ui.painter().circle_stroke(centre, 8.0 + 22.0 * pulse, Stroke::new(2.0, AGENT.gamma_multiply(1.0 - pulse)));
    ui.painter().circle_filled(centre, 5.0, AGENT);
    if let Some((x2, y2)) = p.to {
        let end = at(x2, y2);
        ui.painter().line_segment([centre, end], Stroke::new(3.0, AGENT));
        ui.painter().circle_filled(end, 7.0, AGENT);
    }
    let text = match (p.to.is_some(), p.label.is_empty()) {
        (true, _) => "Swipe".to_string(),
        (false, true) => "Tap".to_string(),
        (false, false) => format!("Tap “{}”", shorten(&p.label, 24)),
    };
    let galley = ui.painter().layout_no_wrap(text, semi_font(13.0), Color32::WHITE);
    let size = galley.size() + vec2(20.0, 10.0);
    let tag = Rect::from_min_size(pos2(rect.left().clamp(phone.left(), (phone.right() - size.x).max(phone.left())), (rect.top() - size.y - 4.0).max(phone.top() + 2.0)), size);
    ui.painter().rect_filled(tag, size.y / 2.0, AGENT);
    ui.painter().galley(tag.min + vec2(10.0, 5.0), galley, Color32::WHITE);
    ui.ctx().request_repaint();
}
