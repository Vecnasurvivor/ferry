//! Phone backend that talks to the phone through the `adb` command (USB, Wi-Fi or Tailscale).

use crate::guard::foreground_package;
use crate::phone::{Phone, Res};
use std::{
    io::Read,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

/// A hung phone or adb server must not hang the agent. Generous: a UI dump on a slow phone takes several seconds.
const TIMEOUT: Duration = Duration::from_secs(30);

/// The adb program: yours on PATH if you have one, otherwise the one shipped next to Ferry.
/// Yours comes first because two adb versions on one computer keep restarting each other's server.
/// On Windows it runs without flashing a console window.
pub fn adb() -> Command {
    let name = format!("adb{}", std::env::consts::EXE_SUFFIX);
    let on_path = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(&name).is_file()));
    let bundled = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(&name))).filter(|p| p.is_file());
    #[allow(unused_mut)]
    let mut c = match bundled {
        Some(p) if !on_path => Command::new(p),
        _ => Command::new(name),
    };
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // CREATE_NO_WINDOW
    c
}

/// Like `Command::output`, but kills the program when it runs past `limit`.
pub fn output_within(cmd: &mut Command, limit: Duration) -> std::io::Result<Output> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    // Read on other threads, or a large screenshot would fill the pipe and never finish.
    let drain = |mut r: Box<dyn Read + Send>| thread::spawn(move || {
        let mut v = Vec::new();
        let _ = r.read_to_end(&mut v);
        v
    });
    let out = drain(Box::new(child.stdout.take().expect("piped")));
    let err = drain(Box::new(child.stderr.take().expect("piped")));
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            // The reader threads are left to end by themselves: something adb started may still hold the pipe.
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, format!("no answer after {} s", limit.as_secs())));
        }
        thread::sleep(Duration::from_millis(10));
    };
    Ok(Output { status, stdout: out.join().unwrap_or_default(), stderr: err.join().unwrap_or_default() })
}

pub struct Adb {
    serial: Option<String>,
}

impl Adb {
    /// Set PHONE_SERIAL (for example 100.64.0.5:5555) when more than one phone is connected.
    pub fn new() -> Self {
        Adb { serial: std::env::var("PHONE_SERIAL").ok().filter(|s| !s.is_empty()) }
    }

    fn exec(&self, args: &[&str], with_serial: bool) -> Result<Vec<u8>, String> {
        let mut c = adb();
        if let (true, Some(s)) = (with_serial, &self.serial) {
            c.args(["-s", s]);
        }
        let out = output_within(c.args(args), TIMEOUT).map_err(|e| match e.kind() {
            std::io::ErrorKind::TimedOut => format!("adb: {e}. The action may or may not have happened: look at the phone before trying again."),
            _ => format!("could not run adb ({e}). Is adb installed and on your PATH?"),
        })?;
        if out.status.success() {
            return Ok(out.stdout);
        }
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { String::from_utf8_lossy(&out.stdout).trim().to_string() } else { err })
    }

    fn shell(&self, cmd: &str) -> Res {
        self.exec(&["shell", cmd], true).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    fn shell_ok(&self, cmd: &str) -> Res {
        self.shell(cmd).map(|_| "ok".to_string())
    }
}

impl Phone for Adb {
    fn devices(&self) -> Res {
        self.exec(&["devices", "-l"], false).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    fn connect(&self, host: &str) -> Res {
        self.exec(&["connect", host], false).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    fn screenshot(&self) -> Result<Vec<u8>, String> {
        self.exec(&["exec-out", "screencap", "-p"], true)
    }

    fn ui(&self) -> Res {
        // Dump to a file: some phones (MIUI) print noisy stack traces on stdout. Retry once, the first dump can be empty.
        let dump = || self.shell("uiautomator dump /sdcard/ui.xml >/dev/null 2>&1; cat /sdcard/ui.xml");
        let mut xml = dump()?;
        if !xml.contains("<node") {
            xml = dump()?;
        }
        Ok(summarize_ui(&xml))
    }

    fn tap(&self, x: i64, y: i64) -> Res {
        self.shell_ok(&format!("input tap {x} {y}"))
    }

    fn swipe(&self, x1: i64, y1: i64, x2: i64, y2: i64, ms: i64) -> Res {
        self.shell_ok(&format!("input swipe {x1} {y1} {x2} {y2} {ms}"))
    }

    fn drag(&self, x1: i64, y1: i64, x2: i64, y2: i64, ms: i64) -> Res {
        self.shell_ok(&format!("input draganddrop {x1} {y1} {x2} {y2} {ms}"))
    }

    fn type_text(&self, text: &str) -> Res {
        if !text.is_ascii() {
            return Err("adb can only type ASCII. Non-English text needs the Ferry Android app.".into());
        }
        // adb input needs %s for spaces; single-quote everything else so the phone shell can't run it.
        let safe = text.replace(' ', "%s").replace('\'', "'\\''");
        self.shell_ok(&format!("input text '{safe}'"))
    }

    fn key(&self, key: &str) -> Res {
        self.shell_ok(&format!("input keyevent KEYCODE_{key}"))
    }

    fn open_app(&self, package: &str) -> Res {
        self.shell_ok(&format!("monkey -p {package} -c android.intent.category.LAUNCHER 1"))
    }

    fn foreground(&self) -> Res {
        // "; true" because grep exits 1 when nothing matches (screen off), which is not an error here.
        self.shell("dumpsys window | grep mCurrentFocus; true").map(|d| foreground_package(&d))
    }
}

fn attr(node: &str, key: &str) -> String {
    let pat = format!(" {key}=\"");
    let Some(i) = node.find(&pat) else { return String::new() };
    let rest = &node[i + pat.len()..];
    let v = &rest[..rest.find('"').unwrap_or(rest.len())];
    v.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#10;", " ").replace("&amp;", "&")
}

/// Turns a uiautomator XML dump into lines like `Wi-Fi [clickable] @ 262,1446`.
pub fn summarize_ui(xml: &str) -> String {
    let mut rows = Vec::new();
    for part in xml.split("<node ").skip(1) {
        // Leading space so the first attribute is found like all the others (attr() looks for " key=").
        let node = &format!(" {}", &part[..part.find('>').unwrap_or(part.len())]);
        let clickable = attr(node, "clickable") == "true";
        let mut label = attr(node, "text");
        if label.is_empty() {
            label = attr(node, "content-desc");
        }
        if label.is_empty() && clickable {
            label = attr(node, "resource-id");
        }
        let nums: Vec<i64> =
            attr(node, "bounds").split(|c: char| !c.is_ascii_digit()).filter_map(|s| s.parse().ok()).collect();
        if label.is_empty() || nums.len() != 4 {
            continue;
        }
        rows.push(format!("{label}{} @ {},{}", if clickable { " [clickable]" } else { "" }, (nums[0] + nums[2]) / 2, (nums[1] + nums[3]) / 2));
    }
    if rows.is_empty() { "(nothing readable on screen)".into() } else { rows.join("\n") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_hung_program_is_killed() {
        let started = Instant::now();
        let e = output_within(Command::new("sleep").arg("30"), Duration::from_millis(200)).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(5));
        let big = output_within(Command::new("head").args(["-c", "1000000", "/dev/zero"]), Duration::from_secs(10)).unwrap();
        assert_eq!(big.stdout.len(), 1_000_000);
    }

    #[test]
    fn summarizes_ui() {
        let xml = r#"<hierarchy><node index="0" text="" resource-id="" clickable="false" bounds="[0,0][1080,2254]"><node text="Wi-Fi &amp; more" content-desc="" resource-id="x" clickable="true" bounds="[100,1400][424,1492]"/><node text="" content-desc="" resource-id="android:id/content" clickable="false" bounds="[0,0][10,10]"/></node></hierarchy>"#;
        assert_eq!(summarize_ui(xml), "Wi-Fi & more [clickable] @ 262,1446");
        assert_eq!(summarize_ui("<hierarchy/>"), "(nothing readable on screen)");
    }
}
