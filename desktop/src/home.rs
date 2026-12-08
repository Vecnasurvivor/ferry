//! What to say about the phone right now, and the recent events, for the phone panel and the pages.

use crate::{stream::Via, theme::*, Ferry};
use eframe::egui::Color32;
use std::fs;

/// What to say about the phone right now.
pub struct Link {
    pub title: String,
    pub detail: &'static str,
    pub color: Color32,
}

/// The newest `n` lines of activity.log as (unix seconds, text).
pub fn events(home: &std::path::Path, n: usize) -> Vec<(u64, String)> {
    fs::read_to_string(home.join("activity.log"))
        .unwrap_or_default()
        .lines()
        .rev()
        .filter_map(|l| l.split_once('\t').and_then(|(t, text)| Some((t.parse().ok()?, text.to_string()))))
        .take(n)
        .collect()
}

impl Ferry {
    /// Two different things count as connected: the picture (`live`) and the link agents and files use (`phone_linked`).
    pub fn link_state(&self) -> Link {
        let linked_name = self.agents.phone_name();
        let name = if linked_name.is_empty() { self.phone_name.lock().unwrap().clone() } else { linked_name };
        let linked = self.agents.snapshot().phone_linked;
        if let Some(stream) = self.live() {
            let detail = match (stream.via, linked) {
                (Via::Usb, true) => stream.way(),
                (Via::Usb, false) => "Screen by USB. Files and agents also need Ferry on the phone, on the same Wi-Fi.",
                _ => "Connected over Wi-Fi",
            };
            return Link { title: name, detail, color: GREEN };
        }
        if linked {
            return Link { title: name, detail: "Connected. The screen is not being shared.", color: GREEN };
        }
        let paired = self.hub.as_ref().map(|h| h.paired()).unwrap_or_default();
        match paired.first() {
            Some(p) => Link { title: p.name.clone(), detail: "Not connected. Ferry is looking for it.", color: ink3() },
            None => Link { title: "No phone yet".into(), detail: "Pair your Android phone to start.", color: ink3() },
        }
    }
}
