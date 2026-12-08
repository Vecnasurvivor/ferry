//! The board's line icons, drawn with the painter (egui has no icon font). Shapes follow Lucide (ISC licence),
//! on a 24 x 24 grid, 1.7 px strokes with round ends.

use eframe::egui::{self, Color32, Painter, Pos2, Shape, Stroke, StrokeKind};
use std::f32::consts::PI;

#[derive(Clone, Copy)]
pub enum Icon {
    Back,
    Home,
    Apps,
    Camera,
    Rotate,
    Clipboard,
    File,
    VolumeUp,
    VolumeDown,
    Power,
    Phone,
    List,
    Shield,
    Terminal,
    Plus,
    Expand,
    Gear,
    Handset,
    Send,
    Search,
    Backspace,
}

/// Draws `icon` centred on `c`, `size` points wide.
pub fn paint(p: &Painter, c: Pos2, size: f32, icon: Icon, color: Color32) {
    let s = size / 24.0;
    let pt = |x: f32, y: f32| Pos2::new(c.x + (x - 12.0) * s, c.y + (y - 12.0) * s);
    let stroke = Stroke::new((1.7 * s).max(1.2), color);
    let line = |pts: &[(f32, f32)]| p.add(Shape::line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), stroke));
    let closed = |pts: &[(f32, f32)]| p.add(Shape::closed_line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), stroke));
    let boxed = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| p.rect_stroke(egui::Rect::from_two_pos(pt(x0, y0), pt(x1, y1)), r * s, stroke, StrokeKind::Middle);
    // Points along an arc, angles in degrees (0 = right, 90 = down).
    let arc = |cx: f32, cy: f32, r: f32, a0: f32, a1: f32| -> Vec<(f32, f32)> {
        (0..=24).map(|i| {
            let a = (a0 + (a1 - a0) * i as f32 / 24.0) * PI / 180.0;
            (cx + r * a.cos(), cy + r * a.sin())
        }).collect()
    };
    match icon {
        Icon::Gear => {
            line(&arc(12.0, 12.0, 3.2, 0.0, 360.0));
            line(&arc(12.0, 12.0, 7.0, 0.0, 360.0));
            for i in 0..8 {
                let a = i as f32 * PI / 4.0;
                line(&[(12.0 + 7.0 * a.cos(), 12.0 + 7.0 * a.sin()), (12.0 + 9.8 * a.cos(), 12.0 + 9.8 * a.sin())]);
            }
        }
        Icon::Back => {
            line(&[(15.0, 5.0), (8.0, 12.0), (15.0, 19.0)]);
        }
        Icon::Home => {
            line(&[(3.0, 11.0), (12.0, 3.5), (21.0, 11.0)]);
            line(&[(5.5, 9.5), (5.5, 20.0), (18.5, 20.0), (18.5, 9.5)]);
            line(&[(10.0, 20.0), (10.0, 14.0), (14.0, 14.0), (14.0, 20.0)]);
        }
        Icon::Apps => {
            boxed(6.0, 6.0, 18.0, 18.0, 3.0);
        }
        Icon::Camera => {
            boxed(3.0, 7.0, 21.0, 19.0, 2.5);
            line(&[(8.0, 7.0), (9.5, 4.5), (14.5, 4.5), (16.0, 7.0)]);
            line(&arc(12.0, 13.0, 3.6, 0.0, 360.0));
        }
        Icon::Rotate => {
            line(&arc(12.0, 12.0, 8.0, -60.0, 210.0));
            line(&[(17.5, 3.5), (18.0, 7.5), (14.0, 8.0)]);
        }
        Icon::Clipboard => {
            boxed(6.0, 5.0, 18.0, 21.0, 2.5);
            boxed(9.0, 3.0, 15.0, 7.0, 1.5);
        }
        Icon::File => {
            line(&[(7.0, 3.0), (14.0, 3.0), (19.0, 8.0), (19.0, 21.0), (7.0, 21.0), (7.0, 3.0)]);
            line(&[(14.0, 3.0), (14.0, 8.0), (19.0, 8.0)]);
        }
        Icon::VolumeUp | Icon::VolumeDown => {
            closed(&[(4.0, 9.5), (8.0, 9.5), (13.0, 5.0), (13.0, 19.0), (8.0, 14.5), (4.0, 14.5)]);
            line(&arc(13.0, 12.0, 4.0, -55.0, 55.0));
            if matches!(icon, Icon::VolumeUp) {
                line(&arc(13.0, 12.0, 8.0, -55.0, 55.0));
            }
        }
        Icon::Power => {
            line(&arc(12.0, 13.0, 7.5, -55.0, 235.0));
            line(&[(12.0, 3.5), (12.0, 12.0)]);
        }
        Icon::Handset => {
            closed(&[(5.5, 3.5), (9.0, 3.5), (10.5, 8.0), (8.5, 9.8), (14.2, 15.5), (16.0, 13.5), (20.5, 15.0), (20.5, 18.5), (18.5, 20.5), (12.0, 19.0), (6.5, 15.0), (3.5, 9.0), (3.5, 5.5)]);
        }
        Icon::Send => {
            closed(&[(3.0, 11.0), (21.0, 3.0), (14.0, 21.0), (11.0, 13.0)]);
            line(&[(11.0, 13.0), (21.0, 3.0)]);
        }
        Icon::Search => {
            line(&arc(10.5, 10.5, 6.5, 0.0, 360.0));
            line(&[(15.5, 15.5), (20.5, 20.5)]);
        }
        Icon::Backspace => {
            closed(&[(8.0, 5.0), (21.0, 5.0), (21.0, 19.0), (8.0, 19.0), (2.5, 12.0)]);
            line(&[(11.5, 9.0), (17.5, 15.0)]);
            line(&[(17.5, 9.0), (11.5, 15.0)]);
        }
        Icon::Phone => {
            boxed(7.0, 2.5, 17.0, 21.5, 2.5);
            line(&[(11.0, 18.5), (13.0, 18.5)]);
        }
        Icon::List => {
            for y in [6.0, 12.0, 18.0] {
                line(&[(9.0, y), (21.0, y)]);
                line(&[(3.5, y), (4.0, y)]);
            }
        }
        Icon::Shield => {
            closed(&[(12.0, 3.0), (19.5, 6.0), (19.5, 12.0), (12.0, 21.0), (4.5, 12.0), (4.5, 6.0)]);
        }
        Icon::Terminal => {
            line(&[(5.0, 7.0), (10.0, 12.0), (5.0, 17.0)]);
            line(&[(12.0, 18.0), (19.0, 18.0)]);
        }
        Icon::Expand => {
            for (cx, cy, dx, dy) in [(4.0, 4.0, 1.0, 1.0), (20.0, 4.0, -1.0, 1.0), (4.0, 20.0, 1.0, -1.0), (20.0, 20.0, -1.0, -1.0)] {
                line(&[(cx + dx * 6.0, cy), (cx, cy), (cx, cy + dy * 6.0)]);
            }
        }
        Icon::Plus => {
            line(&[(12.0, 5.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
    }
}
