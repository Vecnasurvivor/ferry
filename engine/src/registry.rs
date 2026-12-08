//! Registered agents: each has its own token and a list of what it may do. Kept in `agents-registry.json` in the Ferry
//! folder; only a hash of each token is stored. `ferry agent add|list|remove|require` manages it.
//!
//! This separates well-behaved agents and lets you revoke one. It does not stop a hostile program running as you: that
//! can edit these files.

use crate::link::random;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

/// What an agent can be allowed to do.
pub const SCOPES: &[(&str, &str)] = &[
    ("screen.capture", "take screenshots"),
    ("ui.inspect", "read what is on screen"),
    ("ui.interact", "tap, swipe, type, press keys and open apps"),
    ("computer", "see and use this computer (also needs the switch in Ferry)"),
];

/// A file with this name in the Ferry folder turns unregistered agents away.
const REQUIRED: &str = "REGISTERED_ONLY";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub hash: String,
    pub scopes: Vec<String>,
    pub created: u64,
}

pub fn hash(token: &str) -> String {
    crate::hex(&Sha256::digest(token.as_bytes()))
}

/// Every registered agent. A file that exists but cannot be read is an error, never "nobody".
pub fn list(home: &Path) -> Result<Vec<Entry>, String> {
    let file = home.join("agents-registry.json");
    let text = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("could not read {}: {e}", file.display())),
    };
    let broken = || format!("{} is damaged", file.display());
    serde_json::from_str::<Value>(&text)
        .map_err(|_| broken())?
        .as_array()
        .ok_or_else(broken)?
        .iter()
        .map(|a| {
            Some(Entry {
                name: a["name"].as_str()?.into(),
                hash: a["hash"].as_str()?.into(),
                scopes: a["scopes"].as_array()?.iter().filter_map(|s| s.as_str().map(String::from)).collect(),
                created: a["created"].as_u64().unwrap_or(0),
            })
        })
        .map(|e| e.ok_or_else(broken))
        .collect()
}

fn save(home: &Path, agents: &[Entry]) -> Result<(), String> {
    let list: Vec<Value> = agents.iter().map(|a| json!({"name": a.name, "hash": a.hash, "scopes": a.scopes, "created": a.created})).collect();
    let file = home.join("agents-registry.json");
    fs::write(&file, Value::Array(list).to_string()).map_err(|e| format!("could not save {}: {e}", file.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&file, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Registers an agent and returns its token. This is the only time the token is ever visible.
pub fn add(home: &Path, name: &str, scopes: &[&str]) -> Result<String, String> {
    if name.is_empty() || name.len() > 40 || !name.chars().all(|c| c.is_ascii_alphanumeric() || " _-".contains(c)) {
        return Err("A name is 1 to 40 letters, digits, spaces, - or _.".into());
    }
    if scopes.is_empty() {
        return Err("Say what it may do, with --scopes.".into());
    }
    if let Some(bad) = scopes.iter().find(|s| !SCOPES.iter().any(|(k, _)| k == *s)) {
        return Err(format!("There is no scope called {bad}."));
    }
    let mut agents = list(home)?;
    if agents.iter().any(|a| a.name.eq_ignore_ascii_case(name)) {
        return Err(format!("{name} is already registered. Remove it first."));
    }
    let token = crate::hex(&random::<24>());
    agents.push(Entry { name: name.into(), hash: hash(&token), scopes: scopes.iter().map(|s| s.to_string()).collect(), created: crate::now_secs() });
    save(home, &agents)?;
    Ok(token)
}

/// Revokes an agent at once. False when there was no such agent.
pub fn remove(home: &Path, name: &str) -> Result<bool, String> {
    let mut agents = list(home)?;
    let before = agents.len();
    agents.retain(|a| !a.name.eq_ignore_ascii_case(name));
    save(home, &agents)?;
    Ok(agents.len() != before)
}

pub fn required(home: &Path) -> bool {
    home.join(REQUIRED).exists()
}

pub fn require(home: &Path, on: bool) -> Result<(), String> {
    let file = home.join(REQUIRED);
    let done = if on { fs::write(&file, "") } else if file.exists() { fs::remove_file(&file) } else { Ok(()) };
    done.map_err(|e| format!("could not change {}: {e}", file.display()))
}

/// Which scope a tool needs. None: the tool only needs an identity that is still allowed in.
pub fn scope_for(tool: &str) -> Option<&'static str> {
    match tool {
        "phone_devices" | "phone_connect" | "phone_foreground" => None,
        "phone_screenshot" => Some("screen.capture"),
        "phone_ui" | "phone_wait" => Some("ui.inspect"),
        t if t.starts_with("computer_") => Some("computer"),
        // Anything new counts as touching the phone until it is listed here.
        _ => Some("ui.interact"),
    }
}

/// The `ferry agent ...` commands. Returns what to print.
pub fn command(home: &Path, args: &[String]) -> Result<String, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let usage = || {
        let scopes: Vec<String> = SCOPES.iter().map(|(k, what)| format!("  {k:16}{what}")).collect();
        format!("ferry agent add <name> --scopes a,b\nferry agent list\nferry agent remove <name>\nferry agent require on|off   (turn away unregistered agents)\n\nScopes:\n{}", scopes.join("\n"))
    };
    match words.as_slice() {
        ["add", name, "--scopes", scopes] => {
            let scopes: Vec<&str> = scopes.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
            let token = add(home, name, &scopes)?;
            Ok(format!("Registered {name}. Its token, shown only now:\n\n  FERRY_AGENT_TOKEN={token}\n\nPut that in the environment of this agent's MCP server entry."))
        }
        ["list"] => {
            let agents = list(home)?;
            let mut out: Vec<String> = agents.iter().map(|a| format!("{}  {}", a.name, a.scopes.join(","))).collect();
            if out.is_empty() {
                out.push("No registered agents.".into());
            }
            out.push(if required(home) { "Unregistered agents are turned away." } else { "Unregistered agents are let in with full access." }.into());
            Ok(out.join("\n"))
        }
        ["remove", name] => Ok(if remove(home, name)? { format!("Removed {name}. It has no access from now.") } else { format!("There is no agent called {name}.") }),
        ["require", on @ ("on" | "off")] => {
            require(home, *on == "on")?;
            Ok(if *on == "on" { "Unregistered agents are now turned away." } else { "Unregistered agents are let in again." }.into())
        }
        _ => Err(usage()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ferry-registry-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn add_find_and_remove() {
        let h = home("add");
        let token = add(&h, "scout", &["ui.inspect"]).unwrap();
        let agents = list(&h).unwrap();
        assert_eq!((agents[0].name.as_str(), agents[0].hash == hash(&token)), ("scout", true));
        assert!(!fs::read_to_string(h.join("agents-registry.json")).unwrap().contains(&token), "the token is never stored");
        assert!(add(&h, "Scout", &["ui.inspect"]).is_err(), "names are unique");
        assert!(add(&h, "x", &["files.delete"]).is_err(), "unknown scope");
        assert!(add(&h, "a;b", &["ui.inspect"]).is_err());
        assert!(remove(&h, "scout").unwrap());
        assert!(list(&h).unwrap().is_empty());
    }

    #[test]
    fn a_damaged_file_is_an_error_not_an_empty_list() {
        let h = home("broken");
        fs::write(h.join("agents-registry.json"), "{oops").unwrap();
        assert!(list(&h).is_err());
        assert!(add(&h, "scout", &["ui.inspect"]).is_err(), "never overwrite what could not be read");
    }
}
