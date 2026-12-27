//! What the tests with real servers share.
#![allow(dead_code)]
pub mod element;
pub use std::{path::Path, sync::Arc, time::{Duration, Instant}};
pub use tessera::{backend::{Backend, Command}, call::engine::Input, model::*};

pub fn wait<T>(who: &Backend, what: &str, check: impl FnMut(&State) -> Option<T>) -> T { wait_for(who, 25, what, check) }

pub fn wait_for<T>(who: &Backend, seconds: u64, what: &str, mut check: impl FnMut(&State) -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = check(&who.state()) { return found; }
        if start.elapsed() > Duration::from_secs(seconds) {
            // Let go of the state first, or everything after this would fail too.
            let story = { let s = who.state();
            let call = s.call.as_ref().map(|c| (c.connected, c.people.iter().map(|p| format!("{} connected {} heard {} locked {} speaking {} muted {}", p.user_id, p.connected, p.heard, p.locked, p.speaking, p.muted)).collect::<Vec<_>>()));
            format!("timed out waiting for {what}; call: {call:?}, error: {:?}, connection: {:?}, rooms: {:?}, rows: {:?}", s.error, s.connection, s.rooms, s.timeline.rows) };
            panic!("{story}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn find<'a>(s: &'a State, text: &str) -> Option<&'a Message> {
    s.timeline.rows.iter().find_map(|r| match r {
        Row::Message(m) if matches!(&m.body, Body::Text { plain, .. } if plain == text) => Some(&**m),
        _ => None,
    })
}

/// A steady tone, so tests never open a real microphone.
pub fn tone() -> Input {
    use livekit::webrtc::{audio_frame::AudioFrame, audio_source::{AudioSourceOptions, RtcAudioSource, native::NativeAudioSource}};
    let source = NativeAudioSource::new(AudioSourceOptions::default(), 48_000, 1, 100);
    let feed = source.clone();
    tokio::spawn(async move {
        for block in 0u32.. {
            let data: Vec<i16> = (0..480).map(|i| (((block * 480 + i) % 48_000) as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin()).map(|v| (v * 12_000.0) as i16).collect();
            if feed.capture_frame(&AudioFrame { data: data.into(), sample_rate: 48_000, num_channels: 1, samples_per_channel: 480 }).await.is_err() { break; }
        }
    });
    Input::Synthetic(RtcAudioSource::Native(source))
}

pub fn start(dir: &Path) -> Backend {
    // Test sessions have no place in a real keyring.
    if std::env::var_os("TESSERA_TEST_KEYRING").is_none() { unsafe { std::env::set_var("TESSERA_NO_KEYRING", "1"); } }
    if std::env::var_os("RUST_LOG").is_some() { let _ = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_ansi(false).try_init(); }
    // Read while the backend starts, so sessions are started one at a time.
    unsafe { std::env::set_var("TESSERA_DATA_DIR", dir) };
    let backend = Backend::with_input(|| {}, Arc::new(tone));
    wait(&backend, "start", |s| (s.screen != Screen::Starting).then_some(()));
    backend
}

pub fn sign_in(dir: &Path, user: &str) -> Backend {
    let backend = start(dir);
    backend.send(Command::SignIn { homeserver: std::env::var("TESSERA_TEST_HS").expect("TESSERA_TEST_HS"), user: user.into(), password: format!("test-pass-{user}") });
    wait(&backend, "sign-in", |s| (s.screen == Screen::Main && s.connection == Connection::Online).then_some(()));
    backend
}

/// A new account, made the way the app does it.
pub fn sign_up(dir: &Path, user: &str) -> Backend {
    let backend = start(dir);
    let homeserver = std::env::var("TESSERA_TEST_HS").expect("TESSERA_TEST_HS");
    backend.send(Command::LookUp(homeserver.clone()));
    assert_eq!(wait(&backend, "how to register", |s| s.sign_up.clone()), SignUp::Password);
    backend.send(Command::SignUp { homeserver, user: user.into(), password: format!("test-pass-{user}"), token: String::new() });
    wait(&backend, "the new account", |s| (s.screen == Screen::Main && s.connection == Connection::Online).then_some(()));
    backend
}

/// A name nobody has yet.
pub fn fresh(name: &str) -> String { format!("{name}{}x{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() % 1_000_000) }

/// Two new people in a room of their own. The first one made it.
pub fn pair(root: &Path, encrypted: bool, direct: bool) -> (Backend, Backend, String) {
    let (a, b) = (sign_up(&root.join("a"), &fresh("ann")), sign_up(&root.join("b"), &fresh("ben")));
    let ben = b.state().me.user_id.clone();
    if direct { a.send(Command::StartDirect(ben)); }
    else { a.send(Command::CreateRoom { name: "Pair".into(), topic: String::new(), encrypted, public: false, space: false, video: false }); }
    let room = wait(&a, "the room", |s| s.rooms.iter().find(|r| r.id == s.timeline.room).map(|r| r.id.clone()));
    if !direct { a.send(Command::Invite { room: room.clone(), user: b.state().me.user_id.clone() }); }
    wait(&b, "the invitation", |s| s.rooms.iter().any(|r| r.id == room && r.membership == Membership::Invited).then_some(()));
    b.send(Command::Join(room.clone()));
    wait(&b, "joining", |s| (s.timeline.room == room && s.rooms.iter().any(|r| r.id == room && r.membership == Membership::Joined)).then_some(()));
    wait(&a, "both in the room", |s| s.rooms.iter().any(|r| r.id == room && r.members == 2).then_some(()));
    (a, b, room)
}

pub fn say(who: &Backend, text: &str) -> String {
    who.send(Command::Send { text: text.into(), reply_to: None, thread: false });
    wait(who, text, |s| find(s, text).filter(|m| m.delivery == Delivery::Sent).and_then(|m| m.event_id.clone()))
}

pub fn body<T>(s: &State, check: impl Fn(&Message) -> Option<T>) -> Option<T> { s.timeline.rows.iter().find_map(|r| if let Row::Message(m) = r { check(m) } else { None }) }

pub fn no_errors(who: &[&Backend]) { for b in who { assert_eq!(b.state().error, None); } }
