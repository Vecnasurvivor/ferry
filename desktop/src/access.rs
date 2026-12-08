//! Agent Access: who is here now, who is registered and what each may do. The registry itself is `ferry::registry`.

use crate::{theme, theme::*, Ferry};
use eframe::egui::{self, Color32, RichText};
use ferry::{adb::output_within, registry};
use std::{
    path::PathBuf,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

/// Agent programs Ferry can add itself to: their name, command, and the arguments that add and remove an entry for
/// every project.
const CLIENTS: [(&str, &str, &[&str], &[&str]); 2] = [
    ("Claude Code", "claude", &["mcp", "add", "--scope", "user", "ferry", "--"], &["mcp", "remove", "--scope", "user", "ferry"]),
    ("Codex", "codex", &["mcp", "add", "ferry", "--"], &["mcp", "remove", "ferry"]),
];

/// Where the command is. An app started from the menu may not have your shell's PATH, so the usual places count too.
fn find(program: &str) -> Option<PathBuf> {
    let home = ferry::user_home();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::env::split_paths(&path).chain([home.join(".local/bin"), home.join(".npm-global/bin"), home.join("bin"), "/usr/local/bin".into()]);
    // Windows: npm installs claude and codex as .cmd files
    let names = if cfg!(windows) { vec![format!("{program}.exe"), format!("{program}.cmd")] } else { vec![program.to_string()] };
    dirs.flat_map(|d| names.iter().map(move |n| d.join(n)).collect::<Vec<_>>()).find(|p| p.is_file())
}

/// The `ferry` program next to this app, which agents start.
fn ferry_program() -> Option<String> {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(format!("ferry{}", std::env::consts::EXE_SUFFIX)))).filter(|p| p.exists()).map(|p| p.display().to_string())
}

/// What you are typing for a new agent, and the token just made (shown once, kept only in memory).
#[derive(Default)]
pub struct AccessView {
    name: String,
    scopes: Vec<&'static str>,
    token: Option<(String, String)>,
    error: String,
    /// The name whose Remove button was pressed once.
    removing: Option<String>,
    /// What came of the last Connect press (it runs on another thread), and whether it is still running.
    connected: Arc<Mutex<String>>,
    connecting: Arc<AtomicBool>,
}

fn words(scope: &str) -> &str {
    registry::SCOPES.iter().find(|(k, _)| *k == scope).map_or(scope, |(_, what)| what)
}

fn danger(ui: &mut egui::Ui, text: &str) -> bool {
    ui.add(egui::Button::new(RichText::new(text).color(Color32::WHITE).strong()).fill(RED).min_size(egui::vec2(0.0, 34.0))).clicked()
}

impl Ferry {
    /// One press adds Ferry to an agent program on this computer; others get the settings to paste.
    pub fn connect_card(&mut self, ui: &mut egui::Ui) {
        let port = self.agents.port();
        theme::section(ui, "Connect an agent", |ui| {
            let Some(exe) = ferry_program() else {
                ui.label(theme::muted("The `ferry` program is not next to this app. Install Ferry to connect agents."));
                return;
            };
            let busy = self.access.connecting.load(Ordering::Relaxed);
            ui.horizontal_wrapped(|ui| {
                for (name, program, add, remove) in CLIENTS {
                    let Some(cli) = find(program) else { continue };
                    if theme::primary(ui, &format!("Connect {name}")).clicked() && !busy {
                        let (said, busy, exe, ctx) = (self.access.connected.clone(), self.access.connecting.clone(), exe.clone(), ui.ctx().clone());
                        busy.store(true, Ordering::Relaxed);
                        std::thread::spawn(move || {
                            // Replace an older entry of ours; there may be none, which is fine.
                            let _ = output_within(Command::new(&cli).args(remove), Duration::from_secs(40));
                            let result = output_within(Command::new(&cli).args(add).arg(&exe), Duration::from_secs(40));
                            *said.lock().unwrap() = match result {
                                Ok(out) if out.status.success() => format!("{name} is connected. Start a new {name} session to use your phone."),
                                Ok(out) => format!("{name} said no: {}", String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("no reason given")),
                                Err(e) => format!("Could not run {name}: {e}"),
                            };
                            busy.store(false, Ordering::Relaxed);
                            ctx.request_repaint();
                        });
                    }
                }
                if theme::quiet(ui, "Copy settings for another agent").clicked() {
                    ui.ctx().copy_text(serde_json::to_string_pretty(&serde_json::json!({"mcpServers": {"ferry": {"command": exe}}})).unwrap_or_default());
                    *self.access.connected.lock().unwrap() = "Copied. Paste it into that agent's MCP settings.".into();
                }
            });
            if busy {
                ui.label(theme::muted("Connecting…"));
            } else {
                let said = self.access.connected.lock().unwrap().clone();
                if !said.is_empty() {
                    ui.label(theme::muted(&said));
                }
            }
            ui.label(theme::muted(&format!("The agent reaches your phone through this app (local port {port}), so keep Ferry open. Rules and Pause above apply to it.")));
        });
    }

    pub fn agents_cards(&mut self, ui: &mut egui::Ui) {
        // ---- Here now ----
        let snap = self.agents.snapshot();
        theme::section(ui, "Connected now", |ui| {
            if snap.agents.is_empty() {
                ui.label(theme::muted("No agent is connected."));
            }
            for a in &snap.agents {
                ui.horizontal(|ui| {
                    let state = if a.stopped { "stopped" } else if a.paused { "paused" } else if a.working() { a.task.as_str() } else { "idle" };
                    theme::status_dot(ui, if a.stopped || a.paused { ink3() } else { AGENT }, &format!("{} · {state}", a.name));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.push_id(a.id, |ui| {
                            if a.stopped || a.paused {
                                if theme::quiet(ui, "Resume").clicked() {
                                    self.agents.resume(a.id);
                                }
                            } else {
                                if danger(ui, "Stop") {
                                    self.agents.stop(a.id);
                                }
                                if theme::quiet(ui, "Pause").clicked() {
                                    self.agents.pause(a.id, true);
                                }
                            }
                        });
                    });
                });
            }
        });

        // ---- Registered ----
        theme::section(ui, "Registered agents", |ui| {
            let mut required = registry::required(&self.home);
            if crate::setting_row(ui, "Only let registered agents in", "Off: any agent on this computer gets in.", &mut required, GREEN) {
                if let Err(e) = registry::require(&self.home, required) {
                    self.access.error = e;
                }
            }
            match registry::list(&self.home) {
                Err(e) => {
                    ui.label(RichText::new(e).color(RED));
                }
                Ok(list) => {
                    for entry in list {
                        ui.separator();
                        ui.label(theme::semi(&entry.name, 15.0).color(ink()));
                        let can: Vec<&str> = entry.scopes.iter().map(|s| words(s)).collect();
                        ui.label(theme::muted(&format!("May {}", can.join("; "))));
                        ui.push_id(&entry.name, |ui| {
                            if self.access.removing.as_deref() != Some(entry.name.as_str()) {
                                if theme::quiet(ui, "Remove access").clicked() {
                                    self.access.removing = Some(entry.name.clone());
                                }
                            } else {
                                ui.horizontal(|ui| {
                                    if danger(ui, "Remove now") {
                                        if let Err(e) = registry::remove(&self.home, &entry.name) {
                                            self.access.error = e;
                                        }
                                        self.access.removing = None;
                                    }
                                    if theme::quiet(ui, "Keep").clicked() {
                                        self.access.removing = None;
                                    }
                                });
                            }
                        });
                    }
                }
            }
        });

        // ---- Add ----
        let showing = self.access.token.is_some();
        egui::CollapsingHeader::new(theme::semi("Add an agent", 14.0)).default_open(showing).show(ui, |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.access.name).hint_text("A name, such as helper").desired_width(280.0).margin(egui::Margin::symmetric(10, 8)));
            for (key, what) in registry::SCOPES {
                let mut on = self.access.scopes.contains(key);
                if ui.checkbox(&mut on, format!("May {what}")).changed() {
                    if on {
                        self.access.scopes.push(key);
                    } else {
                        self.access.scopes.retain(|s| s != key);
                    }
                }
            }
            if theme::primary(ui, "Create token").clicked() {
                match registry::add(&self.home, self.access.name.trim(), &self.access.scopes) {
                    Ok(token) => {
                        self.access.token = Some((self.access.name.trim().to_string(), token));
                        self.access.name.clear();
                        self.access.scopes.clear();
                        self.access.error.clear();
                    }
                    Err(e) => self.access.error = e,
                }
            }
            if !self.access.error.is_empty() {
                ui.label(RichText::new(&self.access.error).color(RED));
            }
            if let Some((name, token)) = self.access.token.clone() {
                ui.separator();
                ui.label(theme::semi(&format!("{name}'s token, shown only now"), 14.0));
                ui.label(theme::muted("Put it in that agent's MCP settings as FERRY_AGENT_TOKEN. Do not paste it into a chat."));
                ui.horizontal(|ui| {
                    if theme::primary(ui, "Copy token").clicked() {
                        ui.ctx().copy_text(token);
                    }
                    if theme::quiet(ui, "Done").clicked() {
                        self.access.token = None;
                    }
                });
            }
        });
    }
}
