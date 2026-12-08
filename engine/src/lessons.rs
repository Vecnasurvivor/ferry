//! Lessons: screen recordings the person made on purpose, with the Record button in the Ferry window, to teach an agent
//! something. Each is an mp4 in the lessons folder with a small .json next to it (name, what it teaches, length, when).
//! Any agent may list them (`phone_lessons`); only the person can make one, and a protected app is never recorded.

use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Where lessons live: FERRY_LESSONS, or ~/Videos/Ferry.
pub fn dir() -> PathBuf {
    if let Some(d) = crate::guard::env_var("FERRY_LESSONS") {
        return PathBuf::from(d);
    }
    crate::user_home().join("Videos").join("Ferry")
}

#[derive(Debug, PartialEq)]
pub struct Lesson {
    pub name: String,
    pub about: String,
    pub video: PathBuf,
    pub seconds: u64,
    pub created: u64,
}

/// Writes the description next to the recording.
pub fn save(video: &Path, name: &str, about: &str, seconds: u64) -> std::io::Result<()> {
    fs::write(video.with_extension("json"), json!({"name": name, "about": about, "seconds": seconds, "created": crate::now_secs()}).to_string())
}

/// Every lesson whose recording is still there, newest first.
pub fn list(dir: &Path) -> Vec<Lesson> {
    let mut found: Vec<Lesson> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| {
            let v: Value = serde_json::from_str(&fs::read_to_string(&p).ok()?).ok()?;
            let video = p.with_extension("mp4");
            let name = v["name"].as_str()?.to_string();
            video.exists().then(|| Lesson { name, about: v["about"].as_str().unwrap_or("").into(), video, seconds: v["seconds"].as_u64().unwrap_or(0), created: v["created"].as_u64().unwrap_or(0) })
        })
        .collect();
    found.sort_by(|a, b| b.created.cmp(&a.created));
    found
}

/// What `phone_lessons` answers.
pub fn describe(dir: &Path) -> String {
    let lessons = list(dir);
    if lessons.is_empty() {
        return "No lessons yet. The person makes one with Record a lesson in the Ferry window (phone on the cable).".into();
    }
    lessons.iter().map(|l| format!("{} ({} s){}\n  video: {}", l.name, l.seconds, if l.about.is_empty() { String::new() } else { format!(": {}", l.about) }, l.video.display())).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_lesson_is_listed_newest_first_and_only_while_its_video_exists() {
        let d = std::env::temp_dir().join(format!("ferry-lessons-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        assert!(describe(&d).contains("No lessons yet"));
        for (stem, name) in [("a", "Beast rally"), ("b", "Daily gifts")] {
            fs::write(d.join(format!("{stem}.mp4")), b"x").unwrap();
            save(&d.join(format!("{stem}.mp4")), name, "how it is done", 42).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1100)); // the clock has whole seconds
        }
        let l = list(&d);
        assert_eq!(l.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Daily gifts", "Beast rally"]);
        assert!(describe(&d).contains("Beast rally (42 s): how it is done"));
        fs::remove_file(d.join("b.mp4")).unwrap();
        assert_eq!(list(&d).len(), 1, "a lesson whose video is gone is not listed");
        let _ = fs::remove_dir_all(&d);
    }
}
