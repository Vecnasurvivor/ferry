//! This computer, for agents: a picture of the screen, and a virtual mouse and keyboard (Linux uinput, which works under
//! Wayland too; on Windows, SendInput fed the same events). Only used when you turn on "Let agents use this computer" in Ferry.

#[cfg(not(windows))]
use std::{fs::File, io::Write};
use std::{path::Path, sync::Mutex, thread, time::Duration};

/// The main screen as PNG bytes, in real pixels, without any pop-up. Windows' own PowerShell takes it.
#[cfg(windows)]
pub fn screenshot(home: &Path) -> Result<Vec<u8>, String> {
    use std::os::windows::process::CommandExt;
    const SHOT: &str = "Add-Type 'using System.Runtime.InteropServices; public class Dpi { [DllImport(\"user32.dll\")] public static extern bool SetProcessDPIAware(); }'
[Dpi]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$img = New-Object System.Drawing.Bitmap $b.Width, $b.Height
[System.Drawing.Graphics]::FromImage($img).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
$img.Save($env:FERRY_SHOT_FILE, [System.Drawing.Imaging.ImageFormat]::Png)";
    std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
    let file = home.join("shot.png");
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", SHOT])
        .env("FERRY_SHOT_FILE", &file)
        .creation_flags(0x0800_0000) // no console window
        .output()
        .map_err(|e| e.to_string())?;
    let png = std::fs::read(&file).map_err(|_| format!("Ferry cannot take a picture of this screen: {}", String::from_utf8_lossy(&out.stderr).trim()));
    let _ = std::fs::remove_file(&file); // never left lying around
    png
}

/// The whole screen as PNG bytes, without any pop-up.
#[cfg(not(windows))]
pub fn screenshot(home: &Path) -> Result<Vec<u8>, String> {
    let dir = home.join("shot");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let cosmic = std::process::Command::new("cosmic-screenshot").args(["--interactive=false", "--modal=false", "--notify=false", "-s"]).arg(&dir).output();
    let file = std::fs::read_dir(&dir).ok().and_then(|mut d| d.next()).and_then(|e| e.ok()).map(|e| e.path());
    let png = match (cosmic, file) {
        (Ok(_), Some(f)) => std::fs::read(f).map_err(|e| e.to_string()),
        // Other Wayland desktops (sway, Hyprland): grim writes the picture to stdout.
        _ => match std::process::Command::new("grim").arg("-").output() {
            Ok(o) if o.status.success() => Ok(o.stdout),
            _ => Err("Ferry cannot take a picture of this screen (it needs cosmic-screenshot or grim).".into()),
        },
    };
    let _ = std::fs::remove_dir_all(&dir); // never left lying around
    png
}

/// Width and height of a PNG.
pub fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    (png.len() > 24 && &png[1..4] == b"PNG").then(|| (u32::from_be_bytes(png[16..20].try_into().unwrap()), u32::from_be_bytes(png[20..24].try_into().unwrap())))
}

/// When an agent last clicked, scrolled or typed here. Set BEFORE the input goes out (and again after), so the Ferry
/// window already knows when the click lands.
static AGENT_INPUT_AT: Mutex<Option<std::time::Instant>> = Mutex::new(None);

pub fn mark_agent_input() {
    *AGENT_INPUT_AT.lock().unwrap() = Some(std::time::Instant::now());
}

/// True for 2 seconds after an agent's input on this computer. Everything in Ferry that acts as you (approvals, rules,
/// Resume, texts, calls, taps on the phone view) ignores clicks then, so an agent cannot act as you through Ferry's window.
pub fn busy() -> bool {
    recent(*AGENT_INPUT_AT.lock().unwrap())
}

fn recent(at: Option<std::time::Instant>) -> bool {
    at.is_some_and(|t| t.elapsed() < Duration::from_secs(2))
}

#[cfg(target_os = "linux")]
extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}

#[cfg_attr(windows, allow(dead_code))]
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const REL_WHEEL: u16 = 8;
const REL_HWHEEL: u16 = 6;

/// A virtual device made through /dev/uinput. Closing the file removes it.
#[cfg(not(windows))]
struct Device(File);

#[cfg(not(any(target_os = "linux", windows)))]
impl Device {
    fn new(_: &str, _: &[u16], _: Option<(i32, i32)>) -> Result<Device, String> {
        Err("Agents can use the computer on Linux and Windows only, for now.".into())
    }
    fn emit(&self, _: u16, _: u16, _: i32) {}
    fn sync(&self) {}
}

#[cfg(windows)]
use win::Device;

#[cfg(target_os = "linux")]
impl Device {
    #[cfg(target_os = "linux")]
    fn new(name: &str, keys: &[u16], absolute: Option<(i32, i32)>) -> Result<Device, String> {
        use std::os::fd::AsRawFd;
        let f = std::fs::OpenOptions::new().write(true).open("/dev/uinput").map_err(|e| format!("Ferry cannot make a virtual mouse and keyboard ({e}). Your user needs write access to /dev/uinput."))?;
        let fd = f.as_raw_fd();
        let set = |req: u64, v: u16| unsafe { ioctl(fd, req, v as i32) };
        // UI_SET_EVBIT, UI_SET_KEYBIT, UI_SET_RELBIT, UI_SET_ABSBIT
        let (evbit, keybit, relbit, absbit) = (0x4004_5564, 0x4004_5565, 0x4004_5566, 0x4004_5567);
        set(evbit, EV_SYN);
        set(evbit, EV_KEY);
        for &k in keys {
            set(keybit, k);
        }
        if absolute.is_some() {
            set(evbit, EV_ABS);
            set(absbit, 0);
            set(absbit, 1);
            set(evbit, EV_REL);
            set(relbit, REL_WHEEL);
            set(relbit, REL_HWHEEL);
        }
        // struct uinput_user_dev: name[80], input_id (4 x u16), ff_effects_max u32, then absmax/absmin/absfuzz/absflat [64] i32.
        let mut dev = vec![0u8; 80 + 8 + 4 + 4 * 64 * 4];
        let n = name.len().min(79);
        dev[..n].copy_from_slice(&name.as_bytes()[..n]);
        dev[80..88].copy_from_slice(&[0x06, 0, 0x46, 0x46, 0x01, 0, 0x01, 0]); // BUS_VIRTUAL, vendor and product "FF"
        if let Some((w, h)) = absolute {
            dev[92..96].copy_from_slice(&(w - 1).to_ne_bytes());
            dev[96..100].copy_from_slice(&(h - 1).to_ne_bytes());
        }
        (&f).write_all(&dev).map_err(|e| e.to_string())?;
        if unsafe { ioctl(fd, 0x5501) } < 0 {
            return Err("Ferry could not make its virtual input device.".into());
        }
        thread::sleep(Duration::from_millis(400)); // the desktop needs a moment to notice a new device
        Ok(Device(f))
    }

    fn emit(&self, kind: u16, code: u16, value: i32) {
        let mut ev = [0u8; 24]; // struct input_event on 64-bit: timeval (16 bytes), type, code, value
        ev[16..18].copy_from_slice(&kind.to_ne_bytes());
        ev[18..20].copy_from_slice(&code.to_ne_bytes());
        ev[20..24].copy_from_slice(&value.to_ne_bytes());
        let _ = (&self.0).write_all(&ev);
    }

    fn sync(&self) {
        self.emit(EV_SYN, 0, 0);
        thread::sleep(Duration::from_millis(8));
    }
}

/// On Windows the same events go out through SendInput. Linux key codes 1 to 88 are the keyboard's own scan codes,
/// so they pass straight through; the arrows and their neighbours are "extended" scan codes.
#[cfg(windows)]
mod win {
    use super::*;
    use std::cell::Cell;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MouseInput { dx: i32, dy: i32, data: i32, flags: u32, time: u32, extra: usize }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KeyInput { vk: u16, scan: u16, flags: u32, time: u32, extra: usize }
    #[repr(C)]
    union Either { mouse: MouseInput, key: KeyInput }
    #[repr(C)]
    struct Input { kind: u32, either: Either }

    #[link(name = "user32")]
    extern "system" {
        fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
    }

    fn send(input: Input) {
        unsafe { SendInput(1, &input, std::mem::size_of::<Input>() as i32) };
    }

    fn mouse(dx: i32, dy: i32, data: i32, flags: u32) {
        send(Input { kind: 0, either: Either { mouse: MouseInput { dx, dy, data, flags, time: 0, extra: 0 } } });
    }

    /// Linux key code to (scan code, extended).
    fn scan(code: u16) -> (u16, bool) {
        match code {
            102 => (0x47, true), // home
            103 => (0x48, true), // up
            104 => (0x49, true), // page up
            105 => (0x4B, true), // left
            106 => (0x4D, true), // right
            107 => (0x4F, true), // end
            108 => (0x50, true), // down
            109 => (0x51, true), // page down
            110 => (0x52, true), // insert
            111 => (0x53, true), // delete
            125 => (0x5B, true), // Windows key
            c => (c, false),
        }
    }

    /// Mouse or keyboard; the mouse remembers where it is asked to go until the next sync.
    pub struct Device { size: Option<(i32, i32)>, x: Cell<i32>, y: Cell<i32>, moved: Cell<bool> }

    impl Device {
        pub fn new(_: &str, _: &[u16], absolute: Option<(i32, i32)>) -> Result<Device, String> {
            Ok(Device { size: absolute, x: Cell::new(0), y: Cell::new(0), moved: Cell::new(false) })
        }

        pub fn emit(&self, kind: u16, code: u16, value: i32) {
            const WHEEL: u32 = 0x0800;
            const HWHEEL: u32 = 0x1000;
            match (kind, code) {
                (EV_ABS, 0) => { self.x.set(value); self.moved.set(true) }
                (EV_ABS, 1) => { self.y.set(value); self.moved.set(true) }
                (EV_REL, REL_WHEEL) => mouse(0, 0, value * 120, WHEEL), // both: positive is up
                (EV_REL, REL_HWHEEL) => mouse(0, 0, value * 120, HWHEEL),
                (EV_KEY, BTN_LEFT) => mouse(0, 0, 0, if value == 1 { 0x0002 } else { 0x0004 }),
                (EV_KEY, BTN_RIGHT) => mouse(0, 0, 0, if value == 1 { 0x0008 } else { 0x0010 }),
                (EV_KEY, BTN_MIDDLE) => mouse(0, 0, 0, if value == 1 { 0x0020 } else { 0x0040 }),
                (EV_KEY, c) => {
                    let (scan, extended) = scan(c);
                    let flags = 0x0008 | if extended { 0x0001 } else { 0 } | if value == 0 { 0x0002 } else { 0 }; // SCANCODE, EXTENDEDKEY, KEYUP
                    send(Input { kind: 1, either: Either { key: KeyInput { vk: 0, scan, flags, time: 0, extra: 0 } } });
                }
                _ => {}
            }
        }

        pub fn sync(&self) {
            const MOVE: u32 = 0x0001;
            const ABSOLUTE: u32 = 0x8000;
            if let (true, Some((w, h))) = (self.moved.replace(false), self.size) {
                // Absolute moves count 0 to 65535 across the main screen, whatever its scaling.
                let to = |v: i32, n: i32| (v.clamp(0, n - 1) as i64 * 65535 / (n - 1).max(1) as i64) as i32;
                mouse(to(self.x.get(), w), to(self.y.get(), h), 0, MOVE | ABSOLUTE);
            }
            thread::sleep(Duration::from_millis(8));
        }
    }
}

/// The mouse (sized to the screen it was made for) and the keyboard, made the first time an agent needs them.
static DEVICES: Mutex<Option<((i32, i32), Device, Device)>> = Mutex::new(None);

fn with<T>(size: (u32, u32), f: impl FnOnce(&Device, &Device) -> T) -> Result<T, String> {
    let size = (size.0 as i32, size.1 as i32);
    let mut d = DEVICES.lock().unwrap();
    if d.as_ref().is_none_or(|(s, ..)| *s != size) {
        *d = None; // a new screen size: a new mouse
        let keys: Vec<u16> = (1..=248).collect();
        let mouse = Device::new("Ferry agent mouse", &[BTN_LEFT, BTN_RIGHT, BTN_MIDDLE], Some(size))?;
        let keyboard = Device::new("Ferry agent keyboard", &keys, None)?;
        *d = Some((size, mouse, keyboard));
    }
    let (_, mouse, keyboard) = d.as_ref().unwrap();
    Ok(f(mouse, keyboard))
}

/// Clicks at x, y (screen pixels as in the screenshot): left, right or middle, once or twice.
pub fn click(size: (u32, u32), x: i32, y: i32, button: &str, double: bool) -> Result<(), String> {
    let btn = match button {
        "" | "left" => BTN_LEFT,
        "right" => BTN_RIGHT,
        "middle" => BTN_MIDDLE,
        _ => return Err("button is left, right or middle".into()),
    };
    with(size, |m, _| {
        m.emit(EV_ABS, 0, x);
        m.emit(EV_ABS, 1, y);
        m.sync();
        thread::sleep(Duration::from_millis(40));
        for _ in 0..if double { 2 } else { 1 } {
            m.emit(EV_KEY, btn, 1);
            m.sync();
            thread::sleep(Duration::from_millis(30));
            m.emit(EV_KEY, btn, 0);
            m.sync();
            thread::sleep(Duration::from_millis(60));
        }
    })
}

/// Moves the pointer to x, y without clicking (to open a menu that shows on hover).
pub fn point(size: (u32, u32), x: i32, y: i32) -> Result<(), String> {
    with(size, |m, _| {
        m.emit(EV_ABS, 0, x);
        m.emit(EV_ABS, 1, y);
        m.sync();
    })
}

/// Turns the wheel at x, y: positive `down` scrolls down, positive `right` scrolls right.
pub fn scroll(size: (u32, u32), x: i32, y: i32, down: i32, right: i32) -> Result<(), String> {
    with(size, |m, _| {
        m.emit(EV_ABS, 0, x);
        m.emit(EV_ABS, 1, y);
        m.sync();
        for _ in 0..down.unsigned_abs().min(50) {
            m.emit(EV_REL, REL_WHEEL, -down.signum());
            m.sync();
        }
        for _ in 0..right.unsigned_abs().min(50) {
            m.emit(EV_REL, REL_HWHEEL, right.signum());
            m.sync();
        }
    })
}

/// The key code for a name like "enter", "ctrl", "f5" or "a", on a US layout.
fn key_code(name: &str) -> Option<u16> {
    let n = name.to_ascii_lowercase();
    Some(match n.as_str() {
        "esc" | "escape" => 1,
        "backspace" => 14,
        "tab" => 15,
        "enter" | "return" => 28,
        "ctrl" | "control" => 29,
        "shift" => 42,
        "alt" => 56,
        "space" => 57,
        "capslock" => 58,
        "home" => 102,
        "up" => 103,
        "pageup" => 104,
        "left" => 105,
        "right" => 106,
        "end" => 107,
        "down" => 108,
        "pagedown" => 109,
        "insert" => 110,
        "delete" | "del" => 111,
        "super" | "meta" | "win" | "cmd" => 125,
        "f11" => 87,
        "f12" => 88,
        f if f.len() >= 2 && f.starts_with('f') && f[1..].parse::<u16>().is_ok_and(|k| (1..=10).contains(&k)) => 58 + f[1..].parse::<u16>().ok()?,
        c if c.chars().count() == 1 => char_key(c.chars().next()?)?.0,
        _ => return None,
    })
}

/// The key for one character on a US layout, and whether Shift is needed.
fn char_key(c: char) -> Option<(u16, bool)> {
    const ROWS: [(&str, &str, u16); 4] = [("1234567890-=", "!@#$%^&*()_+", 2), ("qwertyuiop[]", "QWERTYUIOP{}", 16), ("asdfghjkl;'`", "ASDFGHJKL:\"~", 30), ("zxcvbnm,./", "ZXCVBNM<>?", 44)];
    for (plain, shifted, first) in ROWS {
        if let Some(i) = plain.chars().position(|p| p == c) {
            return Some((first + i as u16, false));
        }
        if let Some(i) = shifted.chars().position(|p| p == c) {
            return Some((first + i as u16, true));
        }
    }
    match c {
        ' ' => Some((57, false)),
        '\n' => Some((28, false)),
        '\t' => Some((15, false)),
        '\\' => Some((43, false)),
        '|' => Some((43, true)),
        _ => None,
    }
}

/// Every key for this text, or the first character Ferry cannot type (checked before anything is typed).
fn keys_for(text: &str) -> Result<Vec<(u16, bool)>, String> {
    text.chars().map(|c| char_key(c).ok_or(format!("Ferry can only type plain English characters on the computer for now, not “{c}”."))).collect()
}

/// Types text, on a US layout.
pub fn type_text(size: (u32, u32), text: &str) -> Result<(), String> {
    let keys = keys_for(text)?;
    with(size, |_, k| {
        for (code, shift) in keys {
            if shift {
                k.emit(EV_KEY, 42, 1);
            }
            k.emit(EV_KEY, code, 1);
            k.sync();
            k.emit(EV_KEY, code, 0);
            if shift {
                k.emit(EV_KEY, 42, 0);
            }
            k.sync();
        }
    })
}

fn codes_for(combo: &str) -> Result<Vec<u16>, String> {
    combo.split('+').map(|k| key_code(k.trim()).ok_or(format!("Unknown key “{k}”. Use names like enter, esc, ctrl+c, alt+tab, super, f5."))).collect()
}

/// Presses a key or a combination such as "ctrl+c", "alt+tab" or "enter".
pub fn key(size: (u32, u32), combo: &str) -> Result<(), String> {
    let codes = codes_for(combo)?;
    with(size, |_, k| {
        for &c in &codes {
            k.emit(EV_KEY, c, 1);
            k.sync();
        }
        for &c in codes.iter().rev() {
            k.emit(EV_KEY, c, 0);
            k.sync();
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_keys_of_a_us_keyboard() {
        assert_eq!(char_key('a'), Some((30, false)));
        assert_eq!(char_key('A'), Some((30, true)));
        assert_eq!(char_key('!'), Some((2, true)));
        assert_eq!(char_key('0'), Some((11, false)));
        assert_eq!(char_key('/'), Some((53, false)));
        assert_eq!(char_key('?'), Some((53, true)));
        assert_eq!(char_key('"'), Some((40, true)));
        assert_eq!(char_key('é'), None);
        assert_eq!(key_code("ctrl"), Some(29));
        assert_eq!(key_code("F5"), Some(63));
        assert_eq!(key_code("f12"), Some(88));
        assert_eq!(key_code("enter"), Some(28));
        assert_eq!(key_code("bogus"), None);
        assert!(keys_for("héllo").is_err(), "refused before typing anything");
        assert_eq!(codes_for("ctrl+shift+t"), Ok(vec![29, 42, 20]));
        assert!(codes_for("ctrl+nothing").is_err());
    }

    #[test]
    fn the_window_ignores_you_for_two_seconds_after_an_agent_acts() {
        // The shared mark itself is not set here: other tests act as you meanwhile and would be ignored.
        let now = std::time::Instant::now();
        assert!(recent(Some(now)));
        assert!(!recent(now.checked_sub(Duration::from_secs(3))));
        assert!(!recent(None));
    }

    #[test]
    fn reads_a_png_size() {
        let mut png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        png.extend_from_slice(&1920u32.to_be_bytes());
        png.extend_from_slice(&1080u32.to_be_bytes());
        png.push(0);
        assert_eq!(png_size(&png), Some((1920, 1080)));
    }
}

/// On a Windows desktop (CI has one): a real screenshot, and the pointer goes where it is told.
#[cfg(windows)]
#[test]
fn windows_screen_and_pointer() {
    #[repr(C)]
    struct Point { x: i32, y: i32 }
    #[link(name = "user32")]
    extern "system" {
        fn GetCursorPos(p: *mut Point) -> i32;
        fn GetSystemMetrics(i: i32) -> i32;
    }
    let png = screenshot(&std::env::temp_dir().join("ferry-test")).unwrap();
    let size = png_size(&png).expect("a PNG");
    point(size, size.0 as i32 / 4, size.1 as i32 / 3).unwrap();
    thread::sleep(Duration::from_millis(200));
    let mut p = Point { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut p) };
    // This test is not DPI-aware, so it sees scaled coordinates: compare in fractions of the screen.
    let (w, h) = unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) };
    assert!((p.x as f32 / w as f32 - 0.25).abs() < 0.02 && (p.y as f32 / h as f32 - 0.333).abs() < 0.02, "pointer at {},{} of {w}x{h}", p.x, p.y);
}

/// By hand only (`cargo test --release live_point -- --ignored`): moves the pointer to the middle, no click, and saves
/// a picture to FERRY_SHOT so you can see where it landed.
#[test]
#[ignore]
fn live_point() {
    let home = std::env::temp_dir().join("ferry-live");
    let png = screenshot(&home).unwrap();
    let size = png_size(&png).unwrap();
    point(size, size.0 as i32 / 2, size.1 as i32 / 2).unwrap();
    thread::sleep(Duration::from_millis(500));
    std::fs::write(std::env::var("FERRY_SHOT").unwrap(), screenshot(&home).unwrap()).unwrap();
}
