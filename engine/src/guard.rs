//! Safety rules. Best effort, NOT a security boundary: they stop honest mistakes
//! (an agent wandering into your banking app), not a determined attacker.

use std::{env, fs, path::PathBuf};

/// Apps agents may not see or touch unless you allow them. Matched as substrings of the package name.
const SENSITIVE: &[&str] = &[
    "bank", "wallet", "paypal", "payment", "easypaisa", "jazzcash", "sadapay", "nayapay", "phonepe", "paytm",
    "venmo", "binance", "coinbase", "metamask", "trustwallet", "keepass", "bitwarden", "1password", "lastpass",
    "dashlane", "authenticator", "authy",
];

pub fn is_sensitive(pkg: &str, allow: &[String]) -> bool {
    let p = pkg.to_lowercase();
    if p.is_empty() || allow.iter().any(|a| a.to_lowercase() == p) {
        return false;
    }
    SENSITIVE.iter().any(|s| p.contains(s))
}

/// The package of the app on screen, from `dumpsys window` output such as
/// `mCurrentFocus=Window{dd39db0 u0 com.instagram.android/com.instagram.android.MainTabActivity}`.
pub fn foreground_package(dump: &str) -> String {
    const KEY: &str = "mCurrentFocus=Window{";
    let Some(start) = dump.find(KEY) else { return String::new() };
    let inner = &dump[start + KEY.len()..];
    let Some(slash) = inner.find('/') else { return String::new() };
    let token = inner[..slash].rsplit(' ').next().unwrap_or("");
    if token.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) { token.to_string() } else { String::new() }
}

/// User settings. The desktop app and the MCP server share them through files in the home folder:
///   FERRY_READONLY=1 or a file READONLY   agents can look but not touch
///   FERRY_ALLOW=pkg1,pkg2 or allow.txt    apps exempt from the sensitive-app block
///   a file named STOP                         kill switch: every tool refuses until you delete it
pub struct Settings {
    pub readonly: bool,
    pub allow: Vec<String>,
    pub home: PathBuf,
}

impl Settings {
    pub fn from_env() -> Self {
        Self::load(env_var("FERRY_READONLY").is_some_and(|v| v == "1"), &env_var("FERRY_ALLOW").unwrap_or_default(), home_dir())
    }

    /// `env_readonly` and `env_allow` come from the environment; the files in `home` add to them.
    pub fn load(env_readonly: bool, env_allow: &str, home: PathBuf) -> Self {
        let file_allow = fs::read_to_string(home.join("allow.txt")).unwrap_or_default();
        Settings {
            readonly: env_readonly || home.join("READONLY").exists(),
            allow: env_allow
                .split([',', '\n'])
                .chain(file_allow.split([',', '\n']))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            home,
        }
    }

    pub fn stopped(&self) -> bool {
        self.home.join("STOP").exists()
    }
}

/// Reads FERRY_X, and falls back to the old DROIDHAND_X name so existing setups keep working.
pub fn env_var(name: &str) -> Option<String> {
    env::var(name).ok().or_else(|| env::var(name.replacen("FERRY", "DROIDHAND", 1)).ok())
}

/// Where Ferry keeps actions.log, the STOP file and the pairings: $FERRY_HOME, or the per-user config folder.
/// The first run after the rename moves the old `droidhand` folder here.
pub fn home_dir() -> PathBuf {
    let base = if let Ok(d) = env::var("APPDATA") {
        PathBuf::from(d)
    } else if let Ok(d) = env::var("XDG_CONFIG_HOME") {
        PathBuf::from(d)
    } else {
        PathBuf::from(env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config")
    };
    let dir = match env_var("FERRY_HOME") {
        Some(d) => PathBuf::from(d),
        None => {
            let (new, old) = (base.join("ferry"), base.join("droidhand"));
            if !new.exists() && old.exists() {
                let _ = fs::rename(&old, &new);
            }
            new
        }
    };
    let _ = fs::create_dir_all(&dir);
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitive_apps() {
        assert!(is_sensitive("com.hbl.android.hblmobilebanking", &[]));
        assert!(is_sensitive("com.bitwarden.mobile", &[]));
        assert!(is_sensitive("com.paypal.android.p2pmobile", &[]));
        assert!(!is_sensitive("com.android.settings", &[]));
        assert!(!is_sensitive("com.android.chrome", &[]));
        assert!(!is_sensitive("com.jupiter.app", &[]), "no false positive on 'upi' inside words");
        assert!(!is_sensitive("com.example.bank", &["com.example.bank".into()]), "allow-list must win");
        assert!(!is_sensitive("", &[]));
    }

    #[test]
    fn settings_come_from_files_too() {
        let home = std::env::temp_dir().join(format!("ferry-settings-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        let s = Settings::load(false, "", home.clone());
        assert!(!s.readonly && s.allow.is_empty() && !s.stopped());
        fs::write(home.join("READONLY"), "").unwrap();
        fs::write(home.join("allow.txt"), "com.a.bank, com.b.wallet\ncom.c.pay\n").unwrap();
        fs::write(home.join("STOP"), "").unwrap();
        let s = Settings::load(false, "com.env.one", home);
        assert!(s.readonly && s.stopped());
        assert_eq!(s.allow, ["com.env.one", "com.a.bank", "com.b.wallet", "com.c.pay"]);
    }

    #[test]
    fn foreground() {
        assert_eq!(
            foreground_package("  mCurrentFocus=Window{dd39db0 u0 com.instagram.android/com.instagram.android.MainTabActivity}"),
            "com.instagram.android"
        );
        assert_eq!(foreground_package("  mCurrentFocus=Window{1a2b u0 com.example.bank/com.example.Main}"), "com.example.bank");
        assert_eq!(foreground_package("mCurrentFocus=null"), "");
        assert_eq!(foreground_package("nothing here"), "");
    }
}
