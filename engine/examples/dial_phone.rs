//! Acts as the desktop, for checking a real phone without the window: dials the phone's address with its typed
//! code (FERRY_PHONE_ADDR, FERRY_PHONE_CODE), waits for the person to tap Allow, then reports what the phone sends.
//!   cargo run --example dial_phone

use ferry::{
    link::ty,
    pairing::{Hub, Status},
};
use std::{thread, time::{Duration, Instant}};

fn main() {
    let (addr, code) = (std::env::var("FERRY_PHONE_ADDR").expect("set FERRY_PHONE_ADDR"), std::env::var("FERRY_PHONE_CODE").expect("set FERRY_PHONE_CODE"));
    let home = std::env::temp_dir().join(format!("ferry-dial-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let hub = Hub::start(home, "Test computer".into()).expect("could not listen");
    hub.connect_with_code(&addr, &code);

    let started = Instant::now();
    let mut last = String::new();
    let ready = loop {
        let s = format!("{:?}", hub.status());
        if s != last {
            println!("status: {s}");
            last = s;
        }
        if let Some(r) = hub.take_ready() {
            break r;
        }
        if matches!(hub.status(), Status::Denied(_) | Status::Failed(_)) || started.elapsed() > Duration::from_secs(120) {
            println!("gave up");
            return;
        }
        thread::sleep(Duration::from_millis(100));
    };
    println!("paired with {} after {:?}", ready.phone, started.elapsed());

    // Ask for the round trip and count what arrives for a few seconds.
    ready.link.set_recv_timeout(Some(Duration::from_secs(60)));
    let (mut video, mut frames, mut info) = (0usize, 0usize, String::new());
    let t0 = Instant::now();
    let _ = ready.link.send(ty::PING, &0u64.to_be_bytes());
    let until = Instant::now() + Duration::from_secs(8);
    while Instant::now() < until {
        match ready.link.recv() {
            Ok((ty::VIDEO_INFO, b)) => info = String::from_utf8_lossy(&b).into_owned(),
            Ok((ty::VIDEO, b)) => {
                video += b.len();
                frames += 1;
            }
            Ok((ty::PONG, _)) => println!("ping answered in {:?}", t0.elapsed()),
            Ok((other, b)) => println!("frame type {other}, {} bytes", b.len()),
            Err(e) => {
                println!("link ended: {e}");
                break;
            }
        }
    }
    println!("video info: {info}");
    println!("video: {frames} chunks, {video} bytes in about 8 s");
}
