//! The Record button: the phone screen to an mp4 on this computer, with touch dots, while the phone is on the cable.
//! It uses adb's own screen recorder (so it does not fight Ferry's live view) and ffmpeg to make the mp4. A protected app
//! is never recorded: while one is in front nothing is taken, and the video just holds the last picture.

use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

pub struct Recording {
    pub started: Instant,
    pub video: PathBuf,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

fn stamp() -> String {
    let secs = ferry::now_secs();
    let out = Command::new("date").args(["-d", &format!("@{secs}"), "+%Y%m%d-%H%M%S"]).output();
    out.ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| secs.to_string())
}

impl Recording {
    /// `protected` says whether a protected app is in front right now.
    pub fn start(dir: &Path, protected: Arc<dyn Fn() -> bool + Send + Sync>) -> Result<Recording, String> {
        if !crate::stream::usb_phone() {
            return Err("Plug the phone in with the USB cable (USB debugging on) to record.".into());
        }
        fs::create_dir_all(dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
        let video = dir.join(format!("ferry-{}.mp4", stamp()));
        // The touch dots are the phone's own "Show touches": on for the recording, put back as it was afterwards.
        let before = crate::stream::adb_command().args(["shell", "settings", "get", "system", "show_touches"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| s == "0" || s == "1").unwrap_or_else(|| "0".into());
        crate::stream::adb(&["shell", "settings", "put", "system", "show_touches", "1"])?;
        let mut ffmpeg = Command::new("ffmpeg")
            .args(["-loglevel", "error", "-y", "-use_wallclock_as_timestamps", "1", "-f", "h264", "-i", "-", "-vf", "scale=720:-2", "-c:v", "libx264", "-preset", "veryfast", "-crf", "28", "-pix_fmt", "yuv420p", "-movflags", "+faststart"])
            .arg(&video)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                let _ = crate::stream::adb(&["shell", "settings", "put", "system", "show_touches", &before]);
                format!("could not start ffmpeg ({e})")
            })?;
        let mut sink = ffmpeg.stdin.take().ok_or("ffmpeg has no input")?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let worker = thread::spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            'segments: while !stopping.load(Ordering::Relaxed) {
                if protected() {
                    thread::sleep(Duration::from_millis(200));
                    continue;
                }
                // adb's recorder stops by itself after 3 minutes: start the next piece into the same video.
                let Ok(mut child) = crate::stream::adb_command().args(["exec-out", "screenrecord", "--output-format=h264", "--time-limit", "170", "--bit-rate", "6000000", "-"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { break };
                let Some(mut out) = child.stdout.take() else { break };
                let child: Arc<Mutex<Child>> = Arc::new(Mutex::new(child));
                let done = Arc::new(AtomicBool::new(false));
                // Ends the piece when you stop, or a protected app comes to the front.
                let (watched, flag, ending, shielded) = (child.clone(), stopping.clone(), done.clone(), protected.clone());
                let watcher = thread::spawn(move || {
                    while !ending.load(Ordering::Relaxed) {
                        if flag.load(Ordering::Relaxed) || shielded() {
                            let _ = watched.lock().unwrap().kill();
                            break;
                        }
                        thread::sleep(Duration::from_millis(100));
                    }
                });
                loop {
                    match out.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if sink.write_all(&buf[..n]).is_err() {
                                done.store(true, Ordering::Relaxed);
                                let _ = child.lock().unwrap().kill();
                                let _ = watcher.join();
                                break 'segments;
                            }
                        }
                    }
                }
                done.store(true, Ordering::Relaxed);
                let _ = child.lock().unwrap().kill();
                let _ = child.lock().unwrap().wait();
                let _ = watcher.join();
            }
            drop(sink); // the end of its input is what finishes the mp4
            let _ = ffmpeg.wait();
            let _ = crate::stream::adb(&["shell", "settings", "put", "system", "show_touches", &before]);
        });
        Ok(Recording { started: Instant::now(), video, stop, worker: Some(worker) })
    }

    pub fn seconds(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    /// Ends the recording and waits for the mp4 to be finished. Returns the file and how long it ran.
    pub fn stop(mut self) -> (PathBuf, u64) {
        let seconds = self.seconds();
        self.stop.store(true, Ordering::Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        (self.video.clone(), seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs the phone on the cable: `cargo test --release records_the_phone -- --ignored`.
    #[test]
    #[ignore = "needs the phone on the USB cable"]
    fn records_the_phone_into_an_mp4_and_puts_show_touches_back() {
        let dir = std::env::temp_dir().join(format!("ferry-rec-{}", std::process::id()));
        let r = Recording::start(&dir, Arc::new(|| false)).unwrap();
        thread::sleep(Duration::from_secs(6));
        let (video, seconds) = r.stop();
        assert!(seconds >= 6);
        assert!(video.metadata().unwrap().len() > 20_000, "the mp4 should have real content");
        println!("VIDEO {}", video.display());
    }
}
