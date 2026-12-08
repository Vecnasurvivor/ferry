//! Ferry engine: the phone backends, the safety guards and the MCP server. Used by the `ferry`
//! program (MCP over stdin/stdout) and by the desktop app.

pub mod adb;
pub mod agents;
pub mod computer;
pub mod guard;
pub mod lessons;
pub mod link;
pub mod mcp;
pub mod pairing;
pub mod phone;
pub mod registry;
pub mod transfer;

use phone::Phone;

/// Bytes as lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hex back to exactly `N` bytes; None for anything else.
pub(crate) fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let v: Vec<u8> = (0..s.len() / 2).map(|i| u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()).collect::<Option<_>>()?;
    v.try_into().ok()
}

/// Your home folder: HOME, or USERPROFILE on Windows.
pub fn user_home() -> std::path::PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(Into::into).unwrap_or_else(|| ".".into())
}

/// Unix time in seconds.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Which phone the MCP server talks to:
///   FERRY_BACKEND=adb   adb only (no desktop app needed). You choose this: the phone's own rules do not apply to it.
/// Otherwise only the Ferry desktop app's encrypted link (see `agents`). With no link, calls are refused: Ferry never
/// switches to adb by itself, because that would skip every rule on the phone.
pub fn backend(cfg: &guard::Settings) -> Box<dyn Phone> {
    if guard::env_var("FERRY_BACKEND").is_some_and(|v| v == "adb") {
        // adb knows nothing of identities or permissions, so it is off for registered agents and when registration is required.
        if guard::env_var("FERRY_AGENT_TOKEN").is_none() && !registry::required(&cfg.home) {
            return Box::new(adb::Adb::new());
        }
        eprintln!("ferry: FERRY_BACKEND=adb is ignored because agent registration is in use.");
    }
    Box::new(agents::Remote::new(cfg.home.clone(), Box::new(phone::NoLink)))
}
