//! Shares a screen the way it works on Wayland: asked for at the desktop portal, delivered by PipeWire.
//!
//! A portal of our own answers, so nothing has to be clicked. It needs a bus without the real one:
//! `dbus-run-session cargo test --test portal -- --ignored`
#![cfg(target_os = "linux")]
use std::{io::{BufRead, BufReader, Write}, process::{Command, Stdio}};
use tessera::{call::video::{self, Kind}, settings::Calls};

#[test]
#[ignore = "needs dbus-run-session, PipeWire, GStreamer, and Python with dbus and gi"]
fn a_shared_screen_arrives() {
    let mut portal = Command::new("python3").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/common/portal.py")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut said = BufReader::new(portal.stdout.take().unwrap()).lines();
    assert_eq!(said.next().unwrap().unwrap(), "ready");
    // This is how WebRTC decides to ask the portal.
    unsafe { std::env::set_var("XDG_SESSION_TYPE", "wayland"); std::env::set_var("WAYLAND_DISPLAY", "wayland-test"); }
    tessera::call::prepare();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _inside = runtime.enter();
    // Again after it was stopped, as people do.
    for round in 0..3 {
        let (tx, rx) = std::sync::mpsc::channel();
        runtime.spawn_blocking(move || tx.send(video::start(Kind::Screen, "", &Calls::default())));
        let mut capture = rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap_or_else(|_| { eprintln!("no picture in round {round}"); std::process::exit(1) }).unwrap();
        let size = capture.source.video_resolution();
        assert_eq!((size.width, size.height), (640, 360));
        if round == 1 {
            // The desktop ends it, as when the shared window is closed. The call has to hear of that.
            let (tx, rx) = std::sync::mpsc::channel();
            capture.when_over(move |why| tx.send(why).unwrap());
            portal.stdin.as_mut().unwrap().write_all(b"end\n").unwrap();
            assert!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap().contains("ended"));
        }
        drop(capture);
        assert_eq!(said.next().unwrap().unwrap(), "closed", "the desktop is told that it is over");
    }
    drop(portal.stdin.take());
    portal.wait().unwrap();
}
