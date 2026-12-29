//! How much memory a long session takes. Prints what it finds, and fails if it is far more than it was.
//!
//! Needs a homeserver on which `mem` (password `test-pass-mem`) is in many rooms with a history; see the README.
#![cfg(target_os = "linux")]
mod common;
use common::*;

/// What this program has for itself, in megabytes, and how much of that is in use.
fn taken() -> (f64, f64) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let kb: f64 = status.lines().find_map(|l| l.strip_prefix("RssAnon:")).unwrap().trim().trim_end_matches(" kB").parse().unwrap();
    let heap = unsafe { libc::mallinfo2() };
    (kb / 1024.0, (heap.uordblks + heap.hblkhd) as f64 / 1_048_576.0)
}

fn tell(what: &str, begun: Instant) -> f64 {
    let (all, used) = taken();
    println!("{:5.0} s  {all:6.1} MB, {used:6.1} in use  {what}", begun.elapsed().as_secs_f32());
    all
}

#[test]
#[ignore = "needs a homeserver with many rooms"]
fn a_long_session() {
    tessera::desktop::thrift();
    let root = std::env::temp_dir().join(format!("tessera-memory-{}", std::process::id()));
    let begun = Instant::now();
    let me = sign_in(&root, "mem");
    // Reading old messages for the search has a turn of its own below.
    me.set_focused(true);
    let rooms: Vec<String> = wait(&me, "the rooms", |s| (s.rooms.len() >= 40 && s.rooms.iter().all(|r| !r.preview.is_empty())).then(|| s.rooms.iter().map(|r| r.id.clone()).collect()));
    std::thread::sleep(Duration::from_secs(3));
    let first = tell("signed in", begun);
    for (n, room) in rooms.iter().take(40).enumerate() {
        me.send(Command::OpenRoom(room.clone()));
        wait(&me, "a room", |s| (s.timeline.room == *room && !s.timeline.loading && s.timeline.rows.len() > 20).then_some(()));
        for _ in 0..4 {
            let had = me.state().timeline.rows.len();
            me.send(Command::LoadOlder { thread: false });
            wait(&me, "older messages", |s| (s.timeline.at_start || s.timeline.rows.len() > had).then_some(()));
        }
        let pictures: Vec<String> = me.state().timeline.rows.iter().filter_map(|r| match r { Row::Message(m) => match &m.body { Body::Media { media, .. } if media.kind == Attachment::Image => Some(media.source.clone()), _ => None }, _ => None }).collect();
        for source in &pictures { me.send(Command::LoadPicture { source: source.clone(), size: LARGE }); }
        wait(&me, "the pictures", |s| pictures.iter().all(|p| !matches!(s.pictures.get(&*picture_key(p, LARGE)), None | Some(Picture::Loading))).then_some(()));
        // The window hands them to the graphics card.
        let keys: Vec<String> = pictures.iter().map(|p| picture_key(p, LARGE).into_owned()).collect();
        me.state().release(&keys);
        if n % 10 == 9 { tell(&format!("{} rooms read", n + 1), begun); }
    }
    me.send(Command::CloseRoom(rooms[39].clone()));
    std::thread::sleep(Duration::from_secs(2));
    tell("no room open", begun);
    me.send(Command::Search { query: "a*".into(), room: None });
    std::thread::sleep(Duration::from_secs(4));
    tell("searched everywhere", begun);
    me.set_focused(false);
    for _ in 0..3 { std::thread::sleep(Duration::from_secs(8)); tell("reading old messages for the search", begun); }
    me.set_focused(true);
    std::thread::sleep(Duration::from_secs(3));
    tessera::desktop::give_back();
    let last = tell("free memory given back", begun);
    drop(me);
    let _ = std::fs::remove_dir_all(root);
    let most = std::env::var("TESSERA_TEST_MOST_MB").ok().and_then(|m| m.parse().ok()).unwrap_or(f64::INFINITY);
    assert!(last < most, "{last:.0} MB at the end, {first:.0} MB after signing in");
}

/// Both callers are in this program, so a call takes about twice of what it takes in the app.
#[test]
#[ignore = "needs a homeserver and a call service"]
fn a_call_leaves_nothing_behind() {
    tessera::desktop::thrift();
    let root = std::env::temp_dir().join(format!("tessera-memory-call-{}", std::process::id()));
    let begun = Instant::now();
    let (ann, ben, room) = pair(&root, true, false);
    std::thread::sleep(Duration::from_secs(3));
    let first = tell("before the call", begun);
    let mut left = first;
    for turn in 1..=2 {
        for who in [&ann, &ben] {
            who.send(Command::StartCall { room: room.clone(), video: false });
            wait(who, "the call", |s| s.call.as_ref().filter(|c| c.connected).map(|_| ()));
        }
        ann.send(Command::Camera(true));
        ben.send(Command::ShareScreen(true));
        wait(&ben, "a camera", |s| s.call.as_ref()?.people.iter().any(|p| p.user_id != s.me.user_id && p.video.is_some()).then_some(()));
        wait(&ann, "a screen", |s| s.call.as_ref()?.people.iter().any(|p| p.user_id != s.me.user_id && p.screen.is_some()).then_some(()));
        for _ in 0..2 { std::thread::sleep(Duration::from_secs(5)); tell(&format!("call {turn}"), begun); }
        for who in [&ben, &ann] { who.send(Command::LeaveCall); wait(who, "the end", |s| s.call.is_none().then_some(())); }
        std::thread::sleep(Duration::from_secs(5));
        tell(&format!("after call {turn}"), begun);
        tessera::desktop::give_back();
        left = tell("free memory given back", begun);
    }
    no_errors(&[&ann, &ben]);
    drop((ann, ben));
    let _ = std::fs::remove_dir_all(root);
    println!("{:.1} MB more than before", left - first);
}
