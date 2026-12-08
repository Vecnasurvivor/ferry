//! Ferry's look: calm cards on a neutral background, Inter, blue = you, orange = the agent, green = connected or allowed,
//! red = stop. Light or dark: every colour that differs is a function here. The `glass` names are historical.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub const BLUE: Color32 = Color32::from_rgb(0x0A, 0x63, 0xE8);
pub const AGENT: Color32 = Color32::from_rgb(0xFF, 0x8A, 0x1F);
pub const GREEN: Color32 = Color32::from_rgb(0x12, 0x8A, 0x5F);
pub const RED: Color32 = Color32::from_rgb(0xD9, 0x2D, 0x20);

static DARK: AtomicBool = AtomicBool::new(false);

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

fn pick(light: (u8, u8, u8), dark: (u8, u8, u8)) -> Color32 {
    let (r, g, b) = if DARK.load(Ordering::Relaxed) { dark } else { light };
    Color32::from_rgb(r, g, b)
}

/// Main text, then two quieter steps.
pub fn ink() -> Color32 {
    pick((0x11, 0x15, 0x1C), (0xEE, 0xF1, 0xF6))
}
pub fn ink2() -> Color32 {
    pick((0x3A, 0x42, 0x50), (0xCD, 0xD4, 0xDF))
}
pub fn ink3() -> Color32 {
    pick((0x4F, 0x58, 0x66), (0x9C, 0xA6, 0xB6))
}
/// Cards, the sidebar and anything that sits on the background.
pub fn surface() -> Color32 {
    pick((0xFF, 0xFF, 0xFF), (0x1C, 0x22, 0x2D))
}
/// The surface, partly see-through.
pub fn sheen(alpha: u8) -> Color32 {
    let c = surface();
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}
/// A faint darkening on light, a faint lightening on dark: hovers, tracks and thin lines.
pub fn tint(alpha: u8) -> Color32 {
    if DARK.load(Ordering::Relaxed) {
        Color32::from_white_alpha(alpha)
    } else {
        Color32::from_black_alpha(alpha)
    }
}
pub fn hairline() -> Color32 {
    tint(0x16)
}
/// Blue that stays readable as text or an icon on either background.
pub fn accent() -> Color32 {
    pick((0x0A, 0x63, 0xE8), (0x7D, 0xB0, 0xFF))
}
/// The frame of the drawn computer and phone.
pub fn device() -> Color32 {
    pick((0x1A, 0x1F, 0x2B), (0x54, 0x60, 0x75))
}
/// The chosen item in the sidebar, and the screen inside the drawn devices.
pub fn selected() -> Color32 {
    pick((0xE8, 0xF0, 0xFD), (0x24, 0x33, 0x50))
}
fn button_fill(hovered: bool) -> Color32 {
    if hovered {
        pick((0xE2, 0xE6, 0xEB), (0x36, 0x40, 0x51))
    } else {
        pick((0xEE, 0xF0, 0xF3), (0x29, 0x31, 0x40))
    }
}

/// Corner radii from the board.
pub const R_SM: u8 = 10;
pub const R_MD: u8 = 14;

pub fn install(ctx: &egui::Context, dark: bool) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("Inter".into(), Arc::new(FontData::from_static(include_bytes!("../assets/fonts/Inter-Variable.ttf"))));
    fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "Inter".into());
    // The same file at heavier weights: egui 0.37 can set variable-font axes per font.
    for (name, weight) in [("InterSemi", 600.0), ("InterBold", 700.0)] {
        let mut data = FontData::from_static(include_bytes!("../assets/fonts/Inter-Variable.ttf"));
        data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", weight)]);
        fonts.font_data.insert(name.into(), Arc::new(data));
        fonts.families.insert(FontFamily::Name(name.into()), vec![name.into()]);
    }
    ctx.set_fonts(fonts);
    apply(ctx, dark);
}

/// Switches between light and dark, at start and from Settings.
pub fn apply(ctx: &egui::Context, dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = Color32::TRANSPARENT; // the wallpaper shows through
    v.window_fill = surface();
    v.extreme_bg_color = pick((0xFF, 0xFF, 0xFF), (0x12, 0x16, 0x1F)); // text fields
    v.override_text_color = Some(ink());
    v.selection.bg_fill = BLUE;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, hairline());
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
        w.corner_radius = R_SM.into();
        w.bg_stroke = Stroke::NONE;
    }
    v.widgets.inactive.bg_fill = button_fill(false);
    v.widgets.inactive.weak_bg_fill = button_fill(false);
    v.widgets.hovered.weak_bg_fill = button_fill(true);
    v.widgets.hovered.bg_fill = button_fill(true);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(10.0, 10.0);
        s.spacing.button_padding = egui::vec2(14.0, 8.0);
    });
}

/// The calm neutral background behind everything.
pub fn wallpaper(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_filled(rect, 0.0, pick((0xF4, 0xF5, 0xF7), (0x11, 0x15, 0x1D)));
}

/// Inter at semibold, for drawing with the painter.
pub fn semi_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("InterSemi".into()))
}

/// Inter at semibold and bold, for titles and labels.
pub fn semi(text: &str, size: f32) -> RichText {
    RichText::new(text).size(size).family(FontFamily::Name("InterSemi".into()))
}

pub fn bold(text: &str, size: f32) -> RichText {
    RichText::new(text).size(size).family(FontFamily::Name("InterBold".into()))
}

/// The soft drop shadow under cards.
pub fn shadow() -> egui::epaint::Shadow {
    egui::epaint::Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(14) }
}

/// A card.
pub fn glass_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(surface())
        .stroke(Stroke::new(1.0, hairline()))
        .corner_radius(R_MD)
        .inner_margin(egui::Margin::same(18))
}

/// A flat part of a page: a small quiet title, its rows, then a thin line. No boxes.
pub fn section(ui: &mut egui::Ui, title: &str, rows: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(10.0);
    ui.scope(|ui| {
        ui.set_width(ui.available_width().min(720.0));
        ui.label(semi(title, 12.5).color(ink3()));
        ui.add_space(2.0);
        rows(ui);
        ui.add_space(10.0);
        ui.separator();
    });
}

pub fn muted(text: &str) -> RichText {
    RichText::new(text).size(13.5).color(ink3())
}

pub fn heading(text: &str) -> RichText {
    bold(text, 26.0).color(ink())
}

/// Solid blue main action. It never moves on hover: only the colour changes.
pub fn primary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(Color32::WHITE).strong()).fill(BLUE).corner_radius(R_SM).min_size(egui::vec2(0.0, 38.0)))
}

/// Quiet glass button for everything else.
pub fn quiet(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(ink2()).strong()).corner_radius(R_SM).min_size(egui::vec2(0.0, 38.0)))
}

/// Small coloured dot and a label, like "Connected".
pub fn status_dot(ui: &mut egui::Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.5, color);
        ui.label(RichText::new(text).size(13.0).color(ink2()));
    });
}
