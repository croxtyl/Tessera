//! Two real sessions talking through a homeserver.
//!
//! Ignored unless asked for, since it needs a server with open registration:
//! `TESSERA_TEST_HS=http://127.0.0.1:18448 cargo test --test live -- --ignored`
#![recursion_limit = "256"]
mod common;
use common::*;

#[test]
#[ignore = "needs a homeserver"]
fn encrypted_conversation() {
    let root = std::env::temp_dir().join(format!("tessera-live-{}", std::process::id()));
    let (alice, bob) = (sign_in(&root.join("alice"), "alice"), sign_in(&root.join("bob"), "bob"));
    let name = format!("Live {}", std::process::id());
    alice.send(Command::CreateRoom { name: name.clone(), topic: "Testing".into(), encrypted: true, public: false, space: false, video: false });
    let room = wait(&alice, "the new room", |s| s.rooms.iter().find(|r| r.name == name && r.encrypted && s.timeline.room == r.id).map(|r| r.id.clone()));

    let bob_id = bob.state().me.user_id.clone();
    alice.send(Command::Invite { room: room.clone(), user: bob_id });
    wait(&bob, "the invitation", |s| s.rooms.iter().any(|r| r.id == room && r.membership == Membership::Invited).then_some(()));
    bob.send(Command::Join(room.clone()));
    wait(&bob, "joining", |s| (s.timeline.room == room && s.rooms.iter().any(|r| r.id == room && r.membership == Membership::Joined)).then_some(()));
    wait(&alice, "bob in the room", |s| s.rooms.iter().any(|r| r.id == room && r.members == 2).then_some(()));

    alice.send(Command::Send { text: "hello bob".into(), reply_to: None, thread: false });
    let hello = wait(&bob, "a decrypted message", |s| find(s, "hello bob").and_then(|m| m.event_id.clone()));
    bob.send(Command::React { event_id: hello.clone(), key: "👍".into(), thread: false });
    wait(&alice, "the reaction", |s| find(s, "hello bob").filter(|m| m.reactions.iter().any(|r| r.key == "👍" && !r.mine)).map(|_| ()));
    bob.send(Command::Send { text: "hello alice".into(), reply_to: Some(hello.clone()), thread: false });
    wait(&alice, "the reply", |s| find(s, "hello alice").filter(|m| m.reply.as_ref().is_some_and(|r| r.event_id == hello && r.text == "hello bob")).map(|_| ()));
    alice.send(Command::Edit { event_id: hello.clone(), text: "hello again".into(), thread: false });
    wait(&bob, "the edit", |s| find(s, "hello again").filter(|m| m.edited).map(|_| ()));

    bob.send(Command::OpenThread(hello.clone()));
    wait(&bob, "the thread", |s| s.thread.as_ref().filter(|t| !t.1.loading).map(|_| ()));
    bob.send(Command::Send { text: "in a thread".into(), reply_to: None, thread: true });
    wait(&alice, "the thread summary", |s| find(s, "hello again").filter(|m| m.thread_replies == 1).map(|_| ()));
    assert!(find(&alice.state(), "in a thread").is_none(), "thread replies stay out of the main timeline");

    alice.send(Command::Delete { event_id: hello.clone(), thread: false });
    wait(&bob, "the deletion", |s| s.timeline.rows.iter().any(|r| matches!(r, Row::Message(m) if m.event_id.as_deref() == Some(&hello) && m.body == Body::Redacted)).then_some(()));
    assert_eq!((alice.state().error.clone(), bob.state().error.clone()), (None, None));

    // A new launch signs in by itself and can still read the room.
    drop(bob);
    std::thread::sleep(Duration::from_secs(1));
    let bob = start(&root.join("bob"));
    wait(&bob, "the restored room", |s| s.rooms.iter().any(|r| r.id == room).then_some(()));
    // The server's sync brings little for quiet rooms; they still need a time.
    wait(&bob, "previews for unopened rooms", |s| s.rooms.iter().filter(|r| r.membership == Membership::Joined).all(|r| r.time_ms > 0 && !r.preview.is_empty()).then_some(()));
    bob.send(Command::OpenRoom(room));
    wait(&bob, "old messages", |s| find(s, "hello alice").map(|_| ()));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "needs a homeserver and a call service"]
fn encrypted_call() {
    let root = std::env::temp_dir().join(format!("tessera-call-{}", std::process::id()));
    let (alice, bob) = (sign_in(&root.join("alice"), "alice"), sign_in(&root.join("bob"), "bob"));
    let name = format!("Call {}", std::process::id());
    alice.send(Command::CreateRoom { name: name.clone(), topic: String::new(), encrypted: true, public: true, space: false, video: false });
    let room = wait(&alice, "the new room", |s| s.rooms.iter().find(|r| r.name == name && r.encrypted && s.timeline.room == r.id).map(|r| r.id.clone()));
    bob.send(Command::Join(room.clone()));
    wait(&bob, "joining", |s| s.rooms.iter().any(|r| r.id == room && r.membership == Membership::Joined).then_some(()));

    alice.send(Command::StartCall { room: room.clone(), video: false });
    wait(&alice, "alice connected", |s| s.call.as_ref().filter(|c| c.connected && c.encrypted).map(|_| ()));
    wait(&bob, "the call in the room list", |s| s.rooms.iter().any(|r| r.id == room && r.in_call.len() == 1).then_some(()));
    bob.send(Command::StartCall { room: room.clone(), video: false });
    for (who, other) in [(&alice, "@bob"), (&bob, "@alice")] {
        // "speaking" only reflects levels the sender reports; `heard` needs a
        // frame that was really decrypted with the exchanged key.
        wait(who, "the other caller's audio", |s| s.call.as_ref()?.people.iter().find(|p| p.user_id.starts_with(other) && p.connected && p.heard && p.speaking && !p.muted && !p.locked).map(|_| ()));
    }
    // Both go on talking, so neither may seem to stop because of the other.
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        for who in [&alice, &bob] { assert!(who.state().call.as_ref().unwrap().people.iter().all(|p| p.speaking), "someone seems silent"); }
    }
    bob.send(Command::Camera(true));
    alice.send(Command::ShareScreen(true));
    // The test picture is red on the left and blue on the right.
    let right = |f: &Frame| { let at = |x: u32| { let i = ((f.height / 2 * f.width + x) * 4) as usize; [f.pixels[i], f.pixels[i + 1], f.pixels[i + 2]] }; let (l, r) = (at(f.width / 8), at(f.width * 7 / 8)); l[0] > 150 && l[2] < 100 && r[2] > 100 && r[0] < 100 };
    wait(&alice, "bob's camera", |s| s.call.as_ref()?.people.iter().find(|p| p.user_id.starts_with("@bob") && p.video.as_ref().is_some_and(|f| right(f))).map(|_| ()));
    wait(&bob, "alice's screen", |s| s.call.as_ref()?.people.iter().find(|p| p.user_id.starts_with("@alice") && p.screen.as_ref().is_some_and(|f| right(f))).map(|_| ()));
    // Bob doesn't want to see it any more: the server stops sending it, and starts again when he does.
    let id = alice.state().me.clone();
    let screen = |s: &State| s.call.as_ref()?.people.iter().find(|p| p.user_id.starts_with("@alice")).map(|p| (p.hidden, p.screen.as_ref().map(|f| f.serial)));
    let hide = |on| bob.send(Command::HideScreen { user: id.user_id.clone(), device: id.device_id.clone(), on });
    let before = wait(&bob, "the screen moving", |s| screen(s).and_then(|s| s.1).filter(|n| *n > 5));
    hide(true);
    wait(&bob, "the screen hidden", |s| screen(s).filter(|s| *s == (true, None)));
    std::thread::sleep(Duration::from_secs(3));
    hide(false);
    let first = wait(&bob, "the screen again", |s| screen(s).and_then(|s| s.1));
    // Pictures are counted as they arrive, and three seconds of them would be about ninety.
    assert!(first < before + 40, "it was still sent: {before}, then {first}");
    wait(&bob, "the screen moving again", |s| screen(s).and_then(|s| s.1).filter(|n| *n > first + 5));
    // One she shares later is another one.
    hide(true);
    wait(&bob, "the screen hidden again", |s| screen(s).filter(|s| *s == (true, None)));
    alice.send(Command::ShareScreen(false));
    wait(&bob, "nothing left to watch", |s| screen(s).filter(|s| *s == (false, None)));
    alice.send(Command::ShareScreen(true));
    wait(&bob, "the new screen", |s| screen(s).filter(|s| !s.0 && s.1.is_some()));
    wait(&bob, "his own preview", |s| s.call.as_ref()?.people.iter().find(|p| p.user_id.starts_with("@bob") && p.video.is_some()).map(|_| ()));
    bob.send(Command::Camera(false));
    wait(&alice, "bob's camera off", |s| s.call.as_ref()?.people.iter().find(|p| p.user_id.starts_with("@bob") && p.video.is_none()).map(|_| ()));
    bob.send(Command::MuteMicrophone(true));
    wait(&alice, "bob muted", |s| s.call.as_ref()?.people.iter().find(|p| p.user_id.starts_with("@bob") && p.muted).map(|_| ()));
    bob.send(Command::LeaveCall);
    wait(&bob, "the end of the call", |s| s.call.is_none().then_some(()));
    wait(&alice, "bob gone", |s| s.call.as_ref().filter(|c| c.people.len() == 1).map(|_| ()));
    alice.send(Command::LeaveCall);
    wait(&bob, "an empty call", |s| s.rooms.iter().any(|r| r.id == room && r.in_call.is_empty()).then_some(()));
    assert_eq!((alice.state().error.clone(), bob.state().error.clone()), (None, None));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "needs a homeserver"]
fn verification_and_recovery() {
    let root = std::env::temp_dir().join(format!("tessera-verify-{}", std::process::id()));
    let user = format!("carol{}", std::process::id());
    let url = format!("{}/_matrix/client/v3/register", std::env::var("TESSERA_TEST_HS").expect("TESSERA_TEST_HS"));
    let body = serde_json::json!({ "username": user, "password": format!("test-pass-{user}"), "inhibit_login": true, "auth": { "type": "m.login.dummy" } });
    let status = tokio::runtime::Runtime::new().unwrap().block_on(async { reqwest::Client::new().post(url).json(&body).send().await.unwrap().status() });
    assert!(status.is_success());

    let first = sign_in(&root.join("first"), &user);
    wait(&first, "the first session trusting itself", |s| s.verified.then_some(()));
    first.send(Command::CreateRecoveryKey);
    let key = wait(&first, "a recovery key", |s| s.new_recovery_key.clone());
    wait(&first, "recovery", |s| (s.recovery == Recovery::Enabled).then_some(()));

    let second = sign_in(&root.join("second"), &user);
    assert!(!second.state().verified);
    second.send(Command::Verify(None));
    wait(&first, "the request", |s| s.verify.as_ref().filter(|v| v.stage == Stage::Asked).map(|_| ()));
    first.send(Command::AcceptVerification);
    let emoji = |s: &State| s.verify.as_ref().and_then(|v| if let Stage::Compare(e) = &v.stage { Some(e.clone()) } else { None });
    let (a, b) = (wait(&first, "emoji", emoji), wait(&second, "emoji", emoji));
    assert!(a == b && a.len() == 7);
    first.send(Command::CompareResult(true));
    second.send(Command::CompareResult(true));
    wait(&second, "trust", |s| s.verified.then_some(()));

    let third = sign_in(&root.join("third"), &user);
    third.send(Command::Recover("wrong key".into()));
    wait(&third, "a refusal", |s| s.error.clone());
    assert!(!third.state().verified);
    third.send(Command::Recover(key));
    wait(&third, "recovered trust", |s| s.verified.then_some(()));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "needs a homeserver"]
fn ringing_and_receipts() {
    let root = std::env::temp_dir().join(format!("tessera-ring-{}", std::process::id()));
    let (alice, bob) = (sign_in(&root.join("alice"), "alice"), sign_in(&root.join("bob"), "bob"));
    let me = |b: &Backend| b.state().me.user_id.clone();
    let (a, b) = (me(&alice), me(&bob));
    alice.send(Command::StartDirect(b.clone()));
    let room = wait(&alice, "the chat", |s| s.rooms.iter().find(|r| r.id == s.timeline.room && r.direct).map(|r| r.id.clone()));
    wait(&bob, "the chat", |s| s.rooms.iter().any(|r| r.id == room).then_some(()));
    if bob.state().rooms.iter().any(|r| r.id == room && r.membership == Membership::Invited) { bob.send(Command::Join(room.clone())); } else { bob.send(Command::OpenRoom(room.clone())); }
    wait(&bob, "joining", |s| s.rooms.iter().any(|r| r.id == room && r.membership == Membership::Joined).then_some(()));
    wait(&bob, "the timeline", |s| (s.timeline.room == room && !s.timeline.loading).then_some(()));

    let text = format!("read me {}, {b}", std::process::id());
    alice.send(Command::Send { text: text.clone(), reply_to: None, thread: false });
    wait(&bob, "the mention", |s| find(s, &text).filter(|m| m.highlighted).map(|_| ()));
    bob.send(Command::MarkRead { thread: false });
    wait(&alice, "bob's receipt", |s| find(s, &text).filter(|m| !m.read_by.is_empty()).map(|_| ()));

    alice.send(Command::StartCall { room: room.clone(), video: false });
    let ring = wait(&bob, "the ring", |s| s.ringing.clone());
    assert_eq!((ring.room.as_str(), ring.video), (room.as_str(), false));
    wait(&bob, "the caller in the call", |s| s.rooms.iter().any(|r| r.id == room && r.in_call.contains(&a)).then_some(()));
    bob.send(Command::DeclineCall);
    wait(&bob, "the ring to stop", |s| s.ringing.is_none().then_some(()));
    alice.send(Command::LeaveCall);
    wait(&bob, "the call to end", |s| s.rooms.iter().any(|r| r.id == room && r.in_call.is_empty()).then_some(()));
    assert_eq!((alice.state().error.clone(), bob.state().error.clone()), (None, None));
    drop((alice, bob));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
#[ignore = "needs a homeserver"]
fn account_settings() {
    use tessera::backend::account::Action;
    let root = std::env::temp_dir().join(format!("tessera-account-{}", std::process::id()));
    let user = fresh("dora");
    let first = sign_up(&root.join("first"), &user);
    let act = |a: Action| first.send(Command::Account(a));
    wait(&first, "trust in itself", |s| s.verified.then_some(()));
    let second = sign_in(&root.join("second"), &user);
    let other = second.state().me.device_id.clone();

    act(Action::LoadDevices);
    wait(&first, "both sessions", |s| (s.devices.len() == 2 && s.devices.iter().any(|d| d.id == other && !d.current && !d.verified)).then_some(()));
    act(Action::RenameDevice { id: other.clone(), name: "Spare".into() });
    wait(&first, "the new name", |s| s.devices.iter().any(|d| d.name == "Spare").then_some(()));
    act(Action::RemoveDevices { ids: vec![other.clone()], password: "wrong".into() });
    wait(&first, "a refusal", |s| s.error.clone());
    first.send(Command::ClearError);
    act(Action::RemoveDevices { ids: vec![other.clone()], password: format!("test-pass-{user}") });
    wait(&first, "one session left", |s| (s.devices.len() == 1).then_some(()));
    // It asks the server for news every 30 seconds.
    wait_for(&second, 45, "the removed session signed out", |s| (s.screen == Screen::SignedOut).then_some(()));

    act(Action::Load);
    wait(&first, "the account", |s| (s.account.password && !s.account.rules.is_empty()).then_some(()));
    act(Action::Keyword { word: "compost".into(), on: true });
    wait(&first, "the keyword", |s| s.account.keywords.contains(&"compost".into()).then_some(()));
    act(Action::Rule { id: ".m.rule.message".into(), on: false });
    wait(&first, "the rule", |s| (s.account.rules.get(".m.rule.message") == Some(&false)).then_some(()));
    act(Action::Ignore { user: "@spam:tessera.test".into(), on: true });
    wait(&first, "the ignored person", |s| s.account.ignored.contains(&"@spam:tessera.test".into()).then_some(()));
    act(Action::Ignore { user: "@spam:tessera.test".into(), on: false });
    wait(&first, "nobody ignored", |s| s.account.ignored.is_empty().then_some(()));
    first.send(Command::SetDisplayName("Dora D".into()));
    wait(&first, "the name", |s| (s.me.name == "Dora D").then_some(()));
    let picture = root.join("face.png");
    image::RgbImage::from_pixel(64, 64, image::Rgb([200, 80, 20])).save(&picture).unwrap();
    act(Action::SetPicture(Some(picture)));
    let source = wait(&first, "the picture", |s| s.me.avatar.clone());
    first.send(Command::LoadPicture { source: source.clone(), size: 64 });
    wait(&first, "the picture itself", |s| s.pictures.values().any(|p| matches!(p, Picture::Ready(_))).then_some(()));
    first.send(Command::FindPeople(user.clone()));
    wait(&first, "the search for people", |s| Some(!s.busy).filter(|b| *b).map(|_| ()));
    no_errors(&[&first]);

    let new = "another-pass-1".to_owned();
    first.send(Command::ClearNotice);
    wait(&first, "no notice", |s| s.notice.is_none().then_some(()));
    act(Action::ChangePassword { old: format!("test-pass-{user}"), new: new.clone() });
    wait(&first, "the new password", |s| s.notice.clone());
    // A new session shows that the password changed, and that ending the account reaches the others.
    let last = start(&root.join("last"));
    last.send(Command::SignIn { homeserver: std::env::var("TESSERA_TEST_HS").unwrap(), user: user.clone(), password: new.clone() });
    wait(&last, "signing in with the new password", |s| (s.screen == Screen::Main && s.connection == Connection::Online).then_some(()));
    last.send(Command::Account(Action::Deactivate { password: new, erase: false }));
    wait(&last, "the end of the account", |s| (s.screen == Screen::SignedOut).then_some(()));
    wait_for(&first, 45, "the end everywhere", |s| (s.screen == Screen::SignedOut).then_some(()));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "needs a homeserver"]
fn every_kind_of_message() {
    use tessera::backend::{account, compose::Action, rooms};
    let root = std::env::temp_dir().join(format!("tessera-kinds-{}", std::process::id()));
    let (ann, ben, room) = pair(&root, true, false);
    let compose = |a: Action| ann.send(Command::Compose { action: a, reply_to: None, thread: false });

    compose(Action::Poll { question: "Beans?".into(), answers: vec!["Yes".into(), "No".into()], max: 1, secret: false });
    let poll = |s: &State| body(s, |m| if let Body::Poll(p) = &m.body { Some((m.event_id.clone()?, p.clone())) } else { None });
    let (id, asked) = wait(&ben, "the poll", poll);
    ben.send(Command::Vote { event_id: id.clone(), answers: vec![asked.answers[0].id.clone()], thread: false });
    wait(&ann, "ben's vote", |s| poll(s).filter(|p| p.1.answers[0].votes == 1));
    compose(Action::EndPoll(id));
    wait(&ben, "the end of the poll", |s| poll(s).filter(|p| p.1.closed));

    compose(Action::Location { lat: 52.2297, lon: 21.0122, label: "Here".into() });
    wait(&ben, "the place", |s| body(s, |m| matches!(&m.body, Body::Location { geo, .. } if geo.starts_with("geo:52.2297")).then_some(())));
    compose(Action::Formatted { plain: "loud".into(), html: Some("<b>loud</b>".into()), emote: true });
    wait(&ben, "the emote", |s| body(s, |m| matches!(&m.body, Body::Text { emote: true, html: Some(h), .. } if h.contains("<b>")).then_some(())));

    let photo = root.join("photo.png");
    image::RgbImage::from_fn(320, 200, |x, _| if x < 160 { image::Rgb([250, 0, 0]) } else { image::Rgb([0, 0, 250]) }).save(&photo).unwrap();
    compose(Action::File { path: photo.clone(), caption: "Look".into(), clean: true });
    let sent = wait(&ben, "the photo", |s| body(s, |m| if let Body::Media { media, caption: Some(c) } = &m.body && c == "Look" && media.kind == Attachment::Image && media.width == 320 { Some(media.clone()) } else { None }));
    let saved = root.join("saved.png");
    ben.send(Command::Save { source: sent.source, path: saved.clone() });
    wait(&ben, "the saved photo", |_| (std::fs::read(&saved).ok()? == std::fs::read(&photo).unwrap()).then_some(()));

    let sound = root.join("voice.ogg");
    assert!(std::process::Command::new("ffmpeg").args(["-loglevel", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=3", "-c:a", "libopus"]).arg(&sound).status().unwrap().success());
    compose(Action::Voice { path: sound, length_ms: 3000, levels: vec![0.2, 0.9, 0.4] });
    let voice = wait(&ben, "the voice message", |s| body(s, |m| if let Body::Media { media, .. } = &m.body && media.kind == Attachment::Voice && media.duration_ms == 3000 && media.waveform.len() == 3 { Some(media.clone()) } else { None }));
    ben.send(Command::Play(voice.clone()));
    wait(&ben, "playing", |s| s.playback.as_ref().filter(|p| p.source == voice.source && p.at_ms > 300).map(|_| ()));
    ben.send(Command::Playing(tessera::backend::Order::Pause(true)));
    wait(&ben, "a pause", |s| s.playback.as_ref().filter(|p| p.paused).map(|_| ()));
    ben.send(Command::Playing(tessera::backend::Order::Stop));
    wait(&ben, "silence", |s| s.playback.is_none().then_some(()));

    let first = say(&ann, "the first zucchini");
    ann.send(Command::Pin { event_id: first.clone(), pinned: true });
    wait(&ben, "the pin", |s| s.rooms.iter().any(|r| r.id == room && r.pinned.contains(&first)).then_some(()));
    wait(&ben, "the pinned message", |s| s.pinned.iter().any(|r| matches!(r, Row::Message(m) if m.event_id.as_ref() == Some(&first))).then_some(()));
    ann.send(Command::OpenThread(first.clone()));
    wait(&ann, "the thread", |s| s.thread.as_ref().filter(|t| !t.1.loading).map(|_| ()));
    ann.send(Command::Send { text: "in the thread".into(), reply_to: None, thread: true });
    wait(&ben, "the answer in the thread", |s| find(s, "the first zucchini").filter(|m| m.thread_replies == 1).map(|_| ()));
    ben.send(Command::Room { room: room.clone(), action: rooms::Action::Threads });
    wait(&ben, "the list of threads", |s| s.threads.iter().any(|t| t.root == first && t.replies == 1).then_some(()));

    for i in 0..45 { ann.send(Command::Send { text: format!("line {i}"), reply_to: None, thread: false }); }
    wait(&ben, "many lines", |s| find(s, "line 44").map(|_| ()));
    ben.send(Command::OpenAt { room: room.clone(), event_id: first.clone() });
    wait(&ben, "the older part", |s| (s.timeline.focus.as_ref() == Some(&first) && find(s, "the first zucchini").is_some() && find(s, "line 44").is_none()).then_some(()));
    for _ in 0..4 { ben.send(Command::LoadNewer); }
    wait(&ben, "newer lines", |s| find(s, "line 44").map(|_| ()));
    ben.send(Command::OpenDate { room: room.clone(), ms: 0 });
    wait(&ben, "the first day", |s| s.timeline.focus.as_ref().filter(|f| **f != first).map(|_| ()));
    ben.send(Command::OpenRoom(room.clone()));
    wait(&ben, "the present", |s| (s.timeline.focus.is_none() && find(s, "line 44").is_some()).then_some(()));

    // Encrypted, so only this device can find it.
    for only in [Some(room.clone()), None] {
        ben.send(Command::Search { query: "zucchini".into(), room: only });
        wait(&ben, "the search", |s| (!s.search.running && s.search.results.iter().any(|f| f.event_id == first && f.text.contains("zucchini"))).then_some(()));
        ben.send(Command::Search { query: String::new(), room: None });
    }
    ben.send(Command::CreateRoom { name: "Notes".into(), topic: String::new(), encrypted: true, public: false, space: false, video: false });
    let notes = wait(&ben, "another room", |s| s.rooms.iter().find(|r| r.name == "Notes" && r.id == s.timeline.room).map(|r| r.id.clone()));
    ben.send(Command::OpenRoom(room.clone()));
    wait(&ben, "the lines again", |s| (s.timeline.room == room && find(s, "line 44").is_some()).then_some(()));
    ben.send(Command::Compose { action: Action::Forward { event_id: first.clone(), to: notes.clone() }, reply_to: None, thread: false });
    ben.send(Command::OpenRoom(notes));
    wait(&ben, "the forwarded message", |s| find(s, "the first zucchini").map(|_| ()));

    let page = root.join("talk.html");
    ann.send(Command::Room { room: room.clone(), action: rooms::Action::Export { path: page.clone(), format: rooms::Format::Html, media: true } });
    wait(&ann, "the export", |s| s.notice.clone().filter(|n| n.starts_with("Exported")));
    let text = std::fs::read_to_string(&page).unwrap();
    assert!(text.contains("the first zucchini") && text.contains("line 44") && text.contains("Beans?"));

    // Keys can be moved by hand to a session nobody vouches for.
    let keys = root.join("keys.txt");
    ann.send(Command::ClearNotice);
    ann.send(Command::Account(account::Action::ExportKeys { path: keys.clone(), passphrase: "beans".into() }));
    wait(&ann, "the exported keys", |s| s.notice.clone());
    let user = ann.state().me.user_id[1..].split(':').next().unwrap().to_owned();
    let spare = sign_in(&root.join("spare"), &user);
    wait(&spare, "the room in the new session", |s| s.rooms.iter().any(|r| r.id == room).then_some(()));
    spare.send(Command::OpenRoom(room.clone()));
    wait(&spare, "unreadable messages", |s| body(s, |m| (m.body == Body::Undecryptable).then_some(())));
    spare.send(Command::Account(account::Action::ImportKeys { path: keys.clone(), passphrase: "wrong".into() }));
    wait(&spare, "a refusal", |s| s.error.clone());
    spare.send(Command::Account(account::Action::ImportKeys { path: keys, passphrase: "beans".into() }));
    wait(&spare, "readable messages", |s| find(s, "line 44").map(|_| ()));
    no_errors(&[&ann, &ben]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "needs a homeserver"]
fn running_a_room() {
    use tessera::backend::rooms::Action;
    let root = std::env::temp_dir().join(format!("tessera-rooms-{}", std::process::id()));
    let (ann, ben) = (sign_up(&root.join("a"), &fresh("ann")), sign_up(&root.join("b"), &fresh("ben")));
    let ben_id = ben.state().me.user_id.clone();
    ann.send(Command::CreateRoom { name: "Hall".into(), topic: String::new(), encrypted: false, public: false, space: false, video: false });
    let room = wait(&ann, "the room", |s| s.rooms.iter().find(|r| r.name == "Hall" && r.id == s.timeline.room).map(|r| r.id.clone()));
    let act = |a: Action| ann.send(Command::Room { room: room.clone(), action: a });

    act(Action::SetJoin("knock".into()));
    wait(&ann, "the rule", |s| (s.details.join == "knock").then_some(()));
    ben.send(Command::Knock { room: room.clone(), reason: "Please".into() });
    wait(&ben, "the request", |s| s.rooms.iter().any(|r| r.id == room && r.membership == Membership::Knocked).then_some(()));
    wait(&ann, "someone at the door", |s| { if s.details.knocking.is_empty() { act(Action::Load); std::thread::sleep(Duration::from_millis(300)); } s.details.knocking.iter().any(|m| m.user_id == ben_id).then_some(()) });
    act(Action::LetIn(ben_id.clone()));
    wait(&ben, "being let in", |s| s.rooms.iter().any(|r| r.id == room && r.membership == Membership::Invited).then_some(()));
    ben.send(Command::Join(room.clone()));
    wait(&ann, "ben inside", |s| s.members.iter().any(|m| m.user_id == ben_id && !m.invited).then_some(()));

    act(Action::Level { name: "m.room.topic".into(), value: 0 });
    wait(&ann, "the new level", |s| (s.details.levels.get("m.room.topic") == Some(&0)).then_some(()));
    wait(&ben, "ben's topic", |s| { ben.send(Command::SetRoomTopic { room: room.clone(), topic: "By Ben".into() }); std::thread::sleep(Duration::from_millis(400)); s.rooms.iter().any(|r| r.id == room && r.topic == "By Ben").then_some(()) });
    act(Action::UserLevel { user: ben_id.clone(), value: 50 });
    wait(&ann, "ben's role", |s| s.members.iter().any(|m| m.user_id == ben_id && m.power == 50).then_some(()));
    act(Action::SetHistory("joined".into()));
    wait(&ann, "the history rule", |s| (s.details.history == "joined").then_some(()));
    let alias = format!("#{}:tessera.test", fresh("hall"));
    act(Action::AddAlias(alias.clone()));
    wait(&ann, "the address", |s| (s.details.main_alias.as_ref() == Some(&alias)).then_some(()));
    act(Action::BlockServer { name: "evil.example".into(), on: true });
    wait(&ann, "the blocked server", |s| s.details.blocked_servers.contains(&"evil.example".into()).then_some(()));
    act(Action::BlockServer { name: "*.test".into(), on: true });
    wait(&ann, "a refusal to lock out itself", |s| s.error.clone());
    ann.send(Command::ClearError);
    act(Action::AddWidget { name: "Plan".into(), url: "https://plan.example/?room=$matrix_room_id".into() });
    let widget = wait(&ann, "the widget", |s| s.details.widgets.iter().find(|w| w.name == "Plan").map(|w| w.id.clone()));
    act(Action::RemoveWidget(widget));
    wait(&ann, "no widget", |s| s.details.widgets.is_empty().then_some(()));
    act(Action::SendRaw { kind: "org.example.note".into(), state_key: Some(String::new()), content: "{\"text\":\"raw\"}".into() });
    wait(&ann, "the raw event", |s| s.notice.clone());
    act(Action::AllState);
    wait(&ann, "the state", |s| s.raw.as_ref().filter(|r| r.1.contains("org.example.note")).map(|_| ()));

    ann.send(Command::CreateRoom { name: "Yard".into(), topic: String::new(), encrypted: false, public: false, space: true, video: false });
    let space = wait(&ann, "the space", |s| s.rooms.iter().find(|r| r.name == "Yard" && r.is_space).map(|r| r.id.clone()));
    act(Action::PutInSpace { space: space.clone(), on: true });
    wait(&ann, "the room in the space", |s| s.space_children.get(&space).filter(|c| c.contains(&room)).map(|_| ()));
    ann.send(Command::Room { room: space.clone(), action: Action::BrowseSpace });
    wait(&ann, "the space's rooms", |s| s.space_rooms.iter().any(|r| r.name == "Hall").then_some(()));
    act(Action::SetJoin("restricted".into()));
    wait(&ann, "the rule for the space", |s| (s.details.join == "restricted").then_some(()));
    act(Action::PutInSpace { space: space.clone(), on: false });
    wait(&ann, "the room outside", |s| s.space_children.get(&space).is_none_or(|c| !c.contains(&room)).then_some(()));

    ben.send(Command::OpenRoom(room.clone()));
    wait(&ben, "the room", |s| (s.timeline.room == room && !s.timeline.loading).then_some(()));
    let rude = say(&ben, "something rude");
    ann.send(Command::OpenRoom(room.clone()));
    wait(&ann, "the rude message", |s| find(s, "something rude").map(|_| ()));
    ann.send(Command::ClearNotice);
    act(Action::ReportMessage { event_id: rude.clone(), reason: "rude".into() });
    wait(&ann, "the report", |s| s.notice.clone());
    act(Action::RemoveMessages(ben_id.clone()));
    wait(&ben, "the deletion", |s| body(s, |m| (m.event_id.as_ref() == Some(&rude) && m.body == Body::Redacted).then_some(())));
    ann.send(Command::Ban { room: room.clone(), user: ben_id.clone(), reason: "Enough".into() });
    wait(&ben, "the ban", |s| (!s.rooms.iter().any(|r| r.id == room && r.membership == Membership::Joined)).then_some(()));
    act(Action::Load);
    wait(&ann, "the list of banned people", |s| s.details.banned.iter().any(|m| m.user_id == ben_id).then_some(()));
    act(Action::Unban(ben_id.clone()));
    wait(&ann, "nobody banned", |s| s.details.banned.is_empty().then_some(()));
    no_errors(&[&ann]);
    act(Action::Upgrade("12".into()));
    wait(&ann, "the upgraded room", |s| s.rooms.iter().any(|r| r.name == "Hall" && r.id != room).then_some(()));
    let _ = std::fs::remove_dir_all(root);
}

/// The same call in both ways of announcing who takes part, or with one of them for each.
fn call_with_extras(ann_new: bool, ben_new: bool) {
    let root = std::env::temp_dir().join(format!("tessera-extras-{ann_new}-{ben_new}-{}", std::process::id()));
    let (ann, ben, room) = pair(&root, true, false);
    // The newer way has to do without the right to write room state, which ben then lacks.
    if !ben_new { ann.send(Command::AllowCalls(room.clone())); }
    for (b, new) in [(&ann, ann_new), (&ben, ben_new)] { let mut settings = b.state().settings.clone(); settings.new_calls = new; b.send(Command::Configure(settings)); wait(b, "the setting", |s| (s.settings.new_calls == new).then_some(())); }
    ann.send(Command::StartCall { room: room.clone(), video: false });
    wait(&ann, "the call", |s| s.call.as_ref().filter(|c| c.connected).map(|_| ()));
    wait(&ben, "ann in the call", |s| s.rooms.iter().any(|r| r.id == room && r.in_call.len() == 1).then_some(()));
    ben.send(Command::StartCall { room: room.clone(), video: false });
    let (a, b) = (ann.state().me.user_id.clone(), ben.state().me.user_id.clone());
    wait(&ben, "his own call", |s| s.call.as_ref().filter(|c| c.connected && c.people.len() == 2).map(|_| ()));
    let other = |s: &State, who: &str, check: fn(&Caller) -> bool| s.call.as_ref()?.people.iter().find(|p| p.user_id == who && check(p)).map(|_| ());
    wait(&ann, "ben's voice", |s| other(s, &b, |p| p.heard && !p.locked));
    wait(&ben, "ann's voice", |s| other(s, &a, |p| p.heard && !p.locked));
    ann.send(Command::RaiseHand(true));
    wait(&ben, "ann's hand", |s| other(s, &a, |p| p.hand));
    wait(&ann, "her own hand", |s| other(s, &a, |p| p.hand));
    ann.send(Command::RaiseHand(false));
    wait(&ben, "ann's hand down", |s| other(s, &a, |p| !p.hand));
    ben.send(Command::CallReaction("🎉".into()));
    wait(&ann, "ben's reaction", |s| other(s, &b, |p| p.reaction.as_deref() == Some("🎉")));
    wait(&ann, "its end", |s| other(s, &b, |p| p.reaction.is_none()));
    ben.send(Command::LeaveCall);
    wait(&ann, "ben gone", |s| s.call.as_ref().filter(|c| c.people.len() == 1).map(|_| ()));
    ann.send(Command::LeaveCall);
    wait(&ben, "an empty call", |s| s.rooms.iter().any(|r| r.id == room && r.in_call.is_empty()).then_some(()));
    no_errors(&[&ann, &ben]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "needs a homeserver and a call service"]
fn hands_and_reactions() { call_with_extras(false, false); }

#[test]
#[ignore = "needs a homeserver and a call service"]
fn newer_call_signalling() { call_with_extras(true, true); }

#[test]
#[ignore = "needs a homeserver and a call service"]
fn mixed_call_signalling() { call_with_extras(true, false); }

#[test]
#[ignore = "needs a homeserver"]
fn direct_calls() {
    let root = std::env::temp_dir().join(format!("tessera-direct-{}", std::process::id()));
    let (ann, ben, room) = pair(&root, true, true);
    ann.send(Command::StartDirectCall { room: room.clone(), video: true });
    let ring = wait(&ben, "the ring", |s| s.ringing.clone());
    assert!(ring.direct && ring.video && ring.room == room);
    ben.send(Command::AnswerDirectCall);
    let picture = |s: &State, who: &str| s.call.as_ref()?.people.iter().find(|p| p.user_id == who && p.video.as_ref().is_some_and(|f| f.width > 60)).map(|_| ());
    let (a, b) = (ann.state().me.user_id.clone(), ben.state().me.user_id.clone());
    for (me, them) in [(&ann, &b), (&ben, &a)] {
        wait(me, "the connection", |s| s.call.as_ref().filter(|c| c.direct && c.connected).map(|_| ()));
        wait(me, "the other voice", |s| s.call.as_ref()?.people.iter().find(|p| p.user_id == *them && p.heard && p.speaking).map(|_| ()));
    }
    wait(&ben, "ann's picture", |s| picture(s, &a));
    // A shared screen can be hidden, which leaves the camera alone. A later one is shown again.
    let device = ann.state().me.device_id.clone();
    let screen = |s: &State| s.call.as_ref()?.people.iter().find(|p| p.user_id == a).map(|p| (p.hidden, p.screen.is_some(), p.video.is_some()));
    let hide = |on| ben.send(Command::HideScreen { user: a.clone(), device: device.clone(), on });
    ann.send(Command::ShareScreen(true));
    wait(&ben, "ann's screen", |s| screen(s).filter(|s| *s == (false, true, true)));
    hide(true);
    wait(&ben, "ann's screen hidden", |s| screen(s).filter(|s| *s == (true, false, true)));
    hide(false);
    wait(&ben, "ann's screen again", |s| screen(s).filter(|s| *s == (false, true, true)));
    hide(true);
    wait(&ben, "ann's screen hidden again", |s| screen(s).filter(|s| *s == (true, false, true)));
    ann.send(Command::ShareScreen(false));
    wait(&ben, "nothing left to watch", |s| screen(s).filter(|s| *s == (false, false, true)));
    ann.send(Command::ShareScreen(true));
    wait(&ben, "ann's new screen", |s| screen(s).filter(|s| *s == (false, true, true)));
    ann.send(Command::ShareScreen(false));
    ann.send(Command::MuteMicrophone(true));
    wait(&ben, "ann muted", |s| s.call.as_ref()?.people.iter().find(|p| p.user_id == a && p.muted).map(|_| ()));
    ann.send(Command::MuteMicrophone(false));
    // Made to wait, and heard again afterwards.
    ann.send(Command::HoldCall(true));
    wait(&ann, "ann's side to know", |s| s.call.as_ref().filter(|c| c.held && !c.waiting).map(|_| ()));
    wait(&ben, "ben waiting in silence", |s| s.call.as_ref().filter(|c| c.waiting && !c.held && c.people.iter().any(|p| p.user_id == a && !p.speaking)).map(|_| ()));
    ann.send(Command::HoldCall(false));
    wait(&ben, "ben hearing ann again", |s| s.call.as_ref().filter(|c| !c.waiting && c.people.iter().any(|p| p.user_id == a && p.speaking)).map(|_| ()));
    let device = ann.state().me.device_id.clone();
    ben.send(Command::Loudness { user: a.clone(), device, percent: 30 });
    wait(&ben, "ann played quietly", |s| s.call.as_ref()?.people.iter().find(|p| p.user_id == a && p.loudness == 30).map(|_| ()));
    ann.send(Command::LeaveCall);
    wait(&ben, "the end", |s| s.call.is_none().then_some(()));
    // Turned down, and given up before an answer.
    ann.send(Command::StartDirectCall { room: room.clone(), video: false });
    wait(&ben, "the second ring", |s| s.ringing.clone());
    ben.send(Command::DeclineCall);
    wait(&ann, "the refusal", |s| s.error.clone().filter(|e| e.contains("declined") && s.call.is_none()));
    ann.send(Command::ClearError);
    ben.send(Command::StartDirectCall { room: room.clone(), video: false });
    wait(&ann, "ben's ring", |s| s.ringing.clone());
    ben.send(Command::LeaveCall);
    wait(&ann, "the ring to stop", |s| s.ringing.is_none().then_some(()));
    // All of that can be read in the conversation afterwards.
    for (me, missed) in [(&ann, true), (&ben, false)] {
        wait(me, "how the calls went", |s| {
            let calls: Vec<_> = s.timeline.rows.iter().filter_map(|r| match r { Row::Message(m) if matches!(m.body, Body::Call { .. }) => s.calls.get(m.event_id.as_ref()?), _ => None }).collect();
            let [talk, refused, given_up] = calls[..] else { return None };
            (talk.outcome == Outcome::Over && talk.video && talk.length_ms > 1_000 && refused.outcome == Outcome::Declined(b.clone()) && given_up.outcome == Outcome::Unanswered && given_up.missed == missed).then_some(())
        });
    }
    no_errors(&[&ann, &ben]);
    let _ = std::fs::remove_dir_all(root);
}

/// Element on a computer asks to verify. It can't scan codes, so after "Start" only the pictures are left.
/// Before that, a session that was just signed in must not count as verified.
#[test]
#[ignore = "needs a homeserver"]
fn verification_asked_by_one_without_a_camera() {
    use matrix_sdk::{Client, config::SyncSettings, encryption::{EncryptionSettings, verification::{SasState, VerificationRequestState}}, ruma::events::key::verification::VerificationMethod as Way};
    let root = std::env::temp_dir().join(format!("tessera-asked-{}", std::process::id()));
    let user = fresh("rosa");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    // The first session of the account, with an identity of its own.
    let desk = runtime.block_on(async {
        let hs = std::env::var("TESSERA_TEST_HS").unwrap();
        let body = serde_json::json!({ "username": user, "password": format!("test-pass-{user}"), "inhibit_login": true, "auth": { "type": "m.login.dummy" } });
        assert!(reqwest::Client::new().post(format!("{hs}/_matrix/client/v3/register")).json(&body).send().await.unwrap().status().is_success());
        let desk = Client::builder().homeserver_url(hs).with_encryption_settings(EncryptionSettings { auto_enable_cross_signing: true, ..Default::default() }).build().await.unwrap();
        desk.matrix_auth().login_username(&user, &format!("test-pass-{user}")).initial_device_display_name("Desk").send().await.unwrap();
        desk.encryption().wait_for_e2ee_initialization_tasks().await;
        let running = desk.clone();
        tokio::spawn(async move { let _ = running.sync(SyncSettings::default()).await; });
        desk
    });
    let second = sign_in(&root, &user);
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(8) { assert!(!second.state().verified, "verified without anyone checking"); std::thread::sleep(Duration::from_millis(50)); }

    let request = runtime.block_on(async {
        let own = desk.encryption().request_user_identity(desk.user_id().unwrap()).await.unwrap().unwrap();
        own.request_verification_with_methods(vec![Way::SasV1, Way::QrCodeShowV1, Way::ReciprocateV1]).await.unwrap()
    });
    wait(&second, "the request", |s| s.verify.as_ref().filter(|v| v.stage == Stage::Asked).map(|_| ()));
    second.send(Command::AcceptVerification);
    wait(&second, "something other than the same button", |s| s.verify.as_ref().filter(|v| v.stage != Stage::Asked).map(|_| ()));
    let sas = runtime.block_on(async {
        for _ in 0..100 {
            if let VerificationRequestState::Transitioned { verification } = request.state() && let Some(sas) = verification.sas() { sas.accept().await.unwrap(); return sas; }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("nobody started")
    });
    let shown = wait(&second, "emoji", |s| s.verify.as_ref().and_then(|v| if let Stage::Compare(e) = &v.stage { Some(e.clone()) } else { None }));
    let theirs = runtime.block_on(async { for _ in 0..100 { if let Some(e) = sas.emoji() { return e; } tokio::time::sleep(Duration::from_millis(100)).await; } panic!("no emoji") });
    assert!(shown.iter().map(|e| e.0.as_str()).eq(theirs.iter().map(|e| e.symbol)));
    runtime.block_on(sas.confirm()).unwrap();
    second.send(Command::CompareResult(true));
    wait(&second, "the end", |s| s.verify.as_ref().filter(|v| v.stage == Stage::Done).map(|_| ()));
    wait(&second, "trust", |s| s.verified.then_some(()));
    assert!(matches!(sas.state(), SasState::Done { .. } | SasState::Confirmed));
    no_errors(&[&second]);
    let _ = std::fs::remove_dir_all(root);
}

/// A phone reads the code from the screen instead of comparing pictures. The phone is a plain client of the
/// library, as Tessera only shows codes, like Element does on a computer.
#[test]
#[ignore = "needs a homeserver"]
fn verification_by_code() {
    use matrix_sdk::{Client, config::SyncSettings, encryption::verification::{QrVerificationData, VerificationRequestState}, ruma::events::key::verification::{VerificationMethod as Way, request::ToDeviceKeyVerificationRequestEvent}};
    let root = std::env::temp_dir().join(format!("tessera-code-{}", std::process::id()));
    let user = fresh("quinn");
    let first = sign_up(&root, &user);
    wait(&first, "trust in itself", |s| s.verified.then_some(()));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (asked, asks) = std::sync::mpsc::channel();
    let phone = runtime.block_on(async {
        let phone = Client::builder().homeserver_url(std::env::var("TESSERA_TEST_HS").unwrap()).build().await.unwrap();
        phone.matrix_auth().login_username(&user, &format!("test-pass-{user}")).initial_device_display_name("Phone").send().await.unwrap();
        phone.add_event_handler(move |event: ToDeviceKeyVerificationRequestEvent, client: Client| { let asked = asked.clone(); async move {
            if let Some(request) = client.encryption().get_verification_request(&event.sender, &event.content.transaction_id).await { let _ = asked.send(request); }
        } });
        let running = phone.clone();
        tokio::spawn(async move { let _ = running.sync(SyncSettings::default()).await; });
        phone
    });
    let id = phone.device_id().unwrap().to_string();
    first.send(Command::Account(tessera::backend::account::Action::LoadDevices));
    wait(&first, "the phone in the list", |s| s.devices.iter().any(|d| d.id == id && !d.verified).then_some(()));
    std::thread::sleep(Duration::from_secs(1));
    first.send(Command::VerifySession(id.clone()));
    let request = asks.recv_timeout(Duration::from_secs(20)).expect("the request reaches the phone");
    let all = || vec![Way::SasV1, Way::QrCodeScanV1, Way::QrCodeShowV1, Way::ReciprocateV1];
    runtime.block_on(request.accept_with_methods(all())).unwrap();
    let code = wait(&first, "a code on the screen", |s| s.verify.as_ref().and_then(|v| if let Stage::Show(code) = &v.stage { Some(code.clone()) } else { None }));
    let bytes = photographed(&code);
    runtime.block_on(async {
        for _ in 0..100 { if matches!(request.state(), VerificationRequestState::Ready { .. } | VerificationRequestState::Transitioned { .. }) { break; } tokio::time::sleep(Duration::from_millis(100)).await; }
        let scanned = request.scan_qr_code(QrVerificationData::from_bytes(bytes).expect("the right content")).await.unwrap().expect("a verification");
        // Reading the code already answers it.
        assert!(!scanned.is_cancelled());
    });
    wait(&first, "the question whether it worked", |s| s.verify.as_ref().filter(|v| v.stage == Stage::Scanned).map(|_| ()));
    first.send(Command::CompareResult(true));
    wait(&first, "the end", |s| s.verify.as_ref().filter(|v| v.stage == Stage::Done).map(|_| ()));
    wait(&first, "a verified phone", |s| s.devices.iter().any(|d| d.id == id && d.verified).then_some(()));
    no_errors(&[&first]);
    let _ = std::fs::remove_dir_all(root);
}

/// Sections, blocked invitations and rules for pictures belong to the account, not to one session.
#[test]
#[ignore = "needs a homeserver"]
fn choices_follow_the_account() {
    use tessera::backend::common::Action;
    let root = std::env::temp_dir().join(format!("tessera-choices-{}", std::process::id()));
    let user = fresh("cora");
    let first = sign_up(&root.join("first"), &user);
    let second = sign_in(&root.join("second"), &user);
    first.send(Command::CreateRoom { name: "Desk".into(), topic: String::new(), encrypted: false, public: false, space: false, video: false });
    let room = wait(&first, "the room", |s| s.rooms.iter().find(|r| r.name == "Desk").map(|r| r.id.clone()));
    first.send(Command::Common(Action::AddSection { name: "Work".into(), room: Some(room.clone()) }));
    let tag = wait(&second, "the section elsewhere", |s| s.tags.get(&room).filter(|tag| s.common.sections.known.iter().any(|k| k.tag == **tag && k.name == "Work")).cloned());
    second.send(Command::Common(Action::RenameSection { tag: tag.clone(), name: "Job".into() }));
    wait(&first, "the new name", |s| s.common.sections.known.iter().any(|k| k.name == "Job").then_some(()));
    let place = |s: &State| s.common.sections.order.iter().position(|t| *t == tag);
    let before = place(&first.state()).unwrap();
    second.send(Command::Common(Action::MoveSection { tag: tag.clone(), down: false }));
    wait(&first, "the new place", |s| (place(s) == Some(before - 1)).then_some(()));
    first.send(Command::Common(Action::Previews(Previews::Private)));
    wait(&second, "the rule for pictures", |s| (s.common.previews == Previews::Private).then_some(()));
    first.send(Command::Common(Action::RemoveSection(tag.clone())));
    wait(&second, "the room outside again", |s| (s.common.sections.known.is_empty() && !s.tags.contains_key(&room)).then_some(()));
    // Not every server can do this one.
    if first.state().common.can_block {
        first.send(Command::Common(Action::BlockInvites(true)));
        wait(&second, "blocked invitations", |s| s.common.invites_blocked.then_some(()));
        let other = sign_up(&root.join("other"), &fresh("otto"));
        other.send(Command::CreateRoom { name: "Trap".into(), topic: String::new(), encrypted: false, public: false, space: false, video: false });
        let trap = wait(&other, "the other room", |s| s.rooms.iter().find(|r| r.name == "Trap").map(|r| r.id.clone()));
        other.send(Command::Invite { room: trap, user: first.state().me.user_id.clone() });
        wait(&other, "the refusal", |s| s.error.clone());
        assert!(first.state().rooms.iter().all(|r| r.membership != Membership::Invited));
    } else { eprintln!("this server can't block invitations"); }
    no_errors(&[&first, &second]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "needs a homeserver"]
fn lists_zones_polls_and_files() {
    use tessera::backend::{common, compose, lists, rooms};
    let root = std::env::temp_dir().join(format!("tessera-lists-{}", std::process::id()));
    let (ann, ben, room) = pair(&root, true, false);
    let (ann_id, ben_id) = (ann.state().me.user_id.clone(), ben.state().me.user_id.clone());
    ann.send(Command::OpenRoom(room.clone()));
    wait(&ann, "the open room", |s| (s.timeline.room == room && !s.timeline.loading).then_some(()));
    let compose = |action| ann.send(Command::Compose { action, reply_to: None, thread: false });

    // The photo loses its place on the way, the page of the PDF file can be read by the other one.
    let photo = root.join("photo.png");
    let exif = b"MM\0\x2a\0\0\0\x08\0\0\0\0\0\0 GPS of Ann's garden".to_vec();
    { use image::ImageEncoder; let mut e = image::codecs::png::PngEncoder::new(std::fs::File::create(&photo).unwrap()); e.set_exif_metadata(exif).unwrap(); e.write_image(&[90; 12 * 8 * 3], 12, 8, image::ExtendedColorType::Rgb8).unwrap(); }
    compose(compose::Action::File { path: photo.clone(), caption: String::new(), clean: true });
    let got = wait(&ben, "the photo", |s| body(s, |m| if let Body::Media { media, .. } = &m.body { (media.name == "photo.png").then(|| media.clone()) } else { None }));
    let copy = root.join("copy.png");
    ben.send(Command::Save { source: got.source.clone(), path: copy.clone() });
    wait(&ben, "the saved photo", |_| std::fs::metadata(&copy).ok().filter(|m| m.len() > 0));
    std::thread::sleep(std::time::Duration::from_millis(300));
    let bytes = std::fs::read(&copy).unwrap();
    assert!(image::load_from_memory(&bytes).is_ok() && !bytes.windows(3).any(|w| w == b"GPS") && std::fs::read(&photo).unwrap().windows(3).any(|w| w == b"GPS"));

    let plan = root.join("plan.pdf");
    std::fs::write(&plan, include_bytes!("data/two-pages.pdf")).unwrap();
    compose(compose::Action::File { path: plan, caption: String::new(), clean: true });
    let plan = wait(&ben, "the file", |s| body(s, |m| if let Body::Media { media, .. } = &m.body { (media.name == "plan.pdf").then(|| media.clone()) } else { None }));
    unsafe { std::env::set_var("TESSERA_PROGRAM", env!("CARGO_BIN_EXE_tessera")); }
    ben.send(Command::Read { media: plan.clone(), page: 1 });
    let page = wait(&ben, "the page", |s| s.reading.clone().filter(|r| r.picture.is_some() || r.failed.is_some()));
    assert_eq!((page.failed, page.pages, page.picture.map(|p| p.width > p.height)), (None, 2, Some(true)));
    ben.send(Command::Read { media: got, page: 0 });
    wait(&ben, "the refusal of what isn't a PDF", |s| s.reading.as_ref().and_then(|r| r.failed.clone()));
    ben.send(Command::CloseReading);

    compose(compose::Action::Poll { question: "Which day?".into(), answers: vec!["Friday".into(), "Saturday".into()], max: 1, secret: false });
    let poll = wait(&ann, "the poll", |s| body(s, |m| if matches!(&m.body, Body::Poll(_)) { m.event_id.clone() } else { None }));
    compose(compose::Action::EndPoll(poll.clone()));
    wait(&ann, "the end of the poll", |s| body(s, |m| if let Body::Poll(p) = &m.body { p.closed.then_some(()) } else { None }));
    // The list comes from the server, which may not know yet.
    wait(&ben, "the end of the poll", |s| body(s, |m| if let Body::Poll(p) = &m.body { p.closed.then_some(()) } else { None }));
    ann.send(Command::Room { room: room.clone(), action: rooms::Action::Polls });
    let found = wait(&ann, "past polls", |s| s.polls.clone().filter(|p| !p.2));
    assert_eq!(found.1.iter().map(|p| (p.question.as_str(), p.closed, p.event_id.as_str())).collect::<Vec<_>>(), [("Which day?", true, poll.as_str())]);

    // Bridges and how long messages are kept are read from the room.
    for (kind, key, content) in [("m.room.retention", "", r#"{"max_lifetime":864000000}"#), ("uk.half-shot.bridge", "x", r##"{"bridgebot":"@bot:x","protocol":{"id":"irc","displayname":"IRC"},"channel":{"id":"#garden"}}"##)] { ann.send(Command::Room { room: room.clone(), action: tessera::backend::rooms::Action::SendRaw { kind: kind.into(), state_key: Some(key.into()), content: content.into() } }); }
    wait(&ann, "both settings", |s| s.notice.is_some().then_some(()));
    let details = loop {
        ann.send(Command::Room { room: room.clone(), action: rooms::Action::Load });
        std::thread::sleep(std::time::Duration::from_millis(500));
        let found = ann.state().details.clone();
        if found.keep_ms.is_some() && !found.bridges.is_empty() { break found; }
    };
    assert_eq!((details.keep_ms, details.bridges), (Some(864_000_000), vec![["IRC".to_owned(), "#garden".into(), "@bot:x".into()]]));

    // The list follows the account, and its own maker can't get onto it.
    let list = |action| ben.send(Command::Common(common::Action::Lists(action)));
    list(lists::Action::Add { what: ann_id.replace(&ann_id[1..4], "a*"), reason: "spam".into() });
    wait(&ben, "the hidden sender", |s| s.common.banned.iter().any(|b| b.hides(&ann_id) && !b.hides(&ben_id) && Some(&b.list) == s.common.own_list.as_ref()).then_some(()));
    let what = ben.state().common.banned[0].what.clone();
    list(lists::Action::Remove(what));
    wait(&ben, "an empty list", |s| (s.common.banned.is_empty() && s.common.lists.len() == 1).then_some(()));
    list(lists::Action::Add { what: "@*".into(), reason: String::new() });
    wait(&ben, "the refusal", |s| s.error.clone());
    ben.send(Command::ClearError);

    ann.send(Command::Invite { room: room.clone(), user: ann_id.replacen('@', "@nobody-", 1) });
    wait(&ann, "the question about a stranger", |s| s.unsure.clone());
    ann.send(Command::InviteAnyway(false));
    wait(&ann, "no question", |s| s.unsure.is_none().then_some(()));

    ann.send(Command::CreateRoom { name: "Cinema".into(), topic: String::new(), encrypted: true, public: false, space: false, video: true });
    wait(&ann, "the video room", |s| s.rooms.iter().any(|r| r.name == "Cinema" && r.video).then_some(()));

    let mut settings = ann.state().settings.clone();
    (settings.tell_zone, settings.view.zone) = (true, "Asia/Tokyo".into());
    ann.send(Command::Configure(settings));
    let begun = std::time::Instant::now();
    while ben.state().zones.get(&ann_id).is_none_or(|z| z != "Asia/Tokyo") {
        if let Some(e) = ann.state().error.clone() { panic!("the time zone: {e}"); }
        assert!(begun.elapsed().as_secs() < 30, "the time zone never arrived");
        ben.send(Command::AskZone(ann_id.clone()));
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    ben.send(Command::ClearError);
    std::thread::sleep(std::time::Duration::from_millis(200));
    no_errors(&[&ann, &ben]);
    let _ = std::fs::remove_dir_all(root);
}

/// Drawn with a margin and read like a photo.
fn photographed(code: &Code) -> Vec<u8> {
    let side = (code.width + 8) * 6;
    let mut picture = rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| match ((x / 6).checked_sub(4), (y / 6).checked_sub(4)) { (Some(x), Some(y)) if x < code.width && y < code.width && code.dark[y * code.width + x] => 0, _ => 255 });
    let mut bytes = Vec::new();
    picture.detect_grids()[0].decode_to(&mut bytes).expect("a readable code");
    bytes
}

/// Needs the same as `browser_sign_in`. A plain client stands in for the phone with the camera.
#[test]
#[ignore = "needs a homeserver with its own sign-in pages"]
fn sign_in_by_code() {
    use futures_util::StreamExt;
    use matrix_sdk::{Client, authentication::oauth::{qrcode::{GrantLoginProgress, LoginProgress, QrCodeData}, registration::OAuthGrantType}};
    let homeserver = std::env::var("TESSERA_TEST_OAUTH_HS").expect("TESSERA_TEST_OAUTH_HS");
    let root = std::env::temp_dir().join(format!("tessera-link-{}", std::process::id()));
    // Some of these pages can't be filled in without a real browser, so the account may be there already.
    let known = std::env::var("TESSERA_TEST_OAUTH_USER").ok();
    let user = known.clone().unwrap_or_else(|| fresh("lena"));
    unsafe { std::env::set_var("FAKE_USER", &user); if known.is_none() { std::env::set_var("FAKE_NEW", "1"); } }
    // What the person reads from one device and types on the server's page.
    let typed = root.join("typed");
    unsafe { std::env::set_var("FAKE_CODE", &typed); }
    let first = start(&root.join("first"));
    first.send(Command::SignInWithBrowser { homeserver: homeserver.clone(), create: known.is_none() });
    wait(&first, "the new account", |s| (s.screen == Screen::Main && s.connection == Connection::Online && s.verified).then_some(()));
    unsafe { std::env::remove_var("FAKE_NEW"); }
    let shown = |b: &tessera::backend::Backend| QrCodeData::from_bytes(&photographed(&wait(b, "a code", |s| if let Some(Link::Show(code)) = &s.link { Some(code.clone()) } else { None }))).expect("the right content");

    // The phone scans what the app shows, and is signed in with its keys.
    first.send(Command::ShareSignIn);
    let code = shown(&first);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let phone = runtime.block_on(Client::builder().homeserver_url(&homeserver).build()).unwrap();
    let (tell, told) = std::sync::mpsc::channel();
    let signing_in = { let (phone, letters) = (phone.clone(), typed.clone()); runtime.spawn(async move {
        let data = tessera::backend::account::metadata(OAuthGrantType::DeviceCode).unwrap().into();
        let oauth = phone.oauth();
        let login = oauth.login_with_qr_code(Some(&data)).scan(&code);
        let mut progress = Box::pin(login.subscribe_to_progress());
        tokio::spawn(async move { while let Some(now) = progress.next().await { match now {
            LoginProgress::EstablishingSecureChannel(now) => { let _ = tell.send(now.check_code); }
            LoginProgress::WaitingForToken { user_code } => std::fs::write(&letters, user_code).unwrap(),
            _ => {}
        } } });
        login.await.map_err(|e| format!("{e:?}"))
    }) };
    let digits = told.recv_timeout(Duration::from_secs(20)).expect("two digits");
    wait(&first, "the question for the digits", |s| (s.link == Some(Link::Digits)).then_some(()));
    first.send(Command::LinkDigits(digits));
    runtime.block_on(async { tokio::time::timeout(Duration::from_secs(40), signing_in).await }).expect("in time").unwrap().unwrap();
    wait(&first, "the end", |s| (s.link == Some(Link::Done)).then_some(()));
    first.send(Command::CloseLink);
    assert_eq!(phone.user_id().unwrap().as_str(), format!("@{user}:oauth.test"));
    let trusted = runtime.block_on(phone.encryption().get_own_device()).unwrap().unwrap();
    assert!(trusted.is_cross_signed_by_owner(), "the phone has the keys");

    // The other way around: the phone lets a new computer in.
    let second = start(&root.join("second"));
    second.send(Command::SignInWithCode(homeserver));
    let code = shown(&second);
    let (tell, told) = std::sync::mpsc::channel();
    let granting = { let phone = phone.clone(); runtime.spawn(async move {
        let oauth = phone.oauth();
        let grant = oauth.grant_login_with_qr_code().scan(&code);
        let mut progress = Box::pin(grant.subscribe_to_progress());
        tokio::spawn(async move { while let Some(now) = progress.next().await { match now {
            GrantLoginProgress::EstablishingSecureChannel(now) => { let _ = tell.send(now.check_code); }
            GrantLoginProgress::WaitingForAuth { verification_uri, continuation_sender } => {
                let page = verification_uri.to_string();
                let _ = tokio::task::spawn_blocking(move || std::process::Command::new("xdg-open").arg(page).status()).await;
                let _ = continuation_sender.confirm().await;
            }
            _ => {}
        } } });
        grant.await.map_err(|e| format!("{e:?}"))
    }) };
    let digits = told.recv_timeout(Duration::from_secs(20)).expect("two digits");
    wait(&second, "the question for the digits", |s| (s.link == Some(Link::Digits)).then_some(()));
    let _ = std::fs::remove_file(&typed);
    second.send(Command::LinkDigits(digits));
    let letters = wait(&second, "the letters for the page", |s| if let Some(Link::Browser(letters)) = &s.link { Some(letters.clone()) } else { None });
    std::fs::write(&typed, letters).unwrap();
    wait(&second, "the new session", |s| (s.screen == Screen::Main && s.connection == Connection::Online).then_some(()));
    runtime.block_on(async { tokio::time::timeout(Duration::from_secs(20), granting).await }).expect("in time").unwrap().unwrap();
    wait(&second, "trust from the start", |s| s.verified.then_some(()));
    assert_eq!(second.state().me.user_id, format!("@{user}:oauth.test"));
    no_errors(&[&first, &second]);
    let _ = std::fs::remove_dir_all(root);
}

/// Signs up and in on the server's own pages. `xdg-open` has to be a program
/// that fills in the forms, so no real browser is needed.
#[test]
#[ignore = "needs a homeserver with its own sign-in pages"]
fn browser_sign_in() {
    use tessera::backend::account::Action;
    let homeserver = std::env::var("TESSERA_TEST_OAUTH_HS").expect("TESSERA_TEST_OAUTH_HS");
    let root = std::env::temp_dir().join(format!("tessera-browser-{}", std::process::id()));
    let user = fresh("olga");
    unsafe { std::env::set_var("FAKE_USER", &user); std::env::set_var("FAKE_NEW", "1"); }
    let first = start(&root.join("first"));
    first.send(Command::LookUp(homeserver.clone()));
    assert_eq!(wait(&first, "how to register", |s| s.sign_up.clone()), SignUp::Browser);
    first.send(Command::SignInWithBrowser { homeserver: homeserver.clone(), create: true });
    wait(&first, "the new account", |s| (s.screen == Screen::Main && s.connection == Connection::Online).then_some(()));
    assert_eq!(first.state().me.user_id, format!("@{user}:oauth.test"));
    unsafe { std::env::remove_var("FAKE_NEW"); }
    let second = start(&root.join("second"));
    second.send(Command::SignInWithBrowser { homeserver, create: false });
    wait(&second, "the second session", |s| (s.screen == Screen::Main && s.connection == Connection::Online).then_some(()));
    first.send(Command::Account(Action::Load));
    wait(&first, "the page to manage the account", |s| s.account.manage.clone().filter(|_| !s.account.password));
    first.send(Command::Account(Action::LoadDevices));
    wait(&first, "both sessions", |s| (s.devices.len() == 2 && s.devices.iter().all(|d| d.name.contains("Tessera"))).then_some(()));
    // A new launch goes on without the browser.
    drop(second);
    std::thread::sleep(Duration::from_secs(1));
    let second = start(&root.join("second"));
    wait(&second, "the restored session", |s| (s.screen == Screen::Main && s.connection == Connection::Online).then_some(()));
    no_errors(&[&first, &second]);
    let _ = std::fs::remove_dir_all(root);
}

/// A real widget page in the real widget window. Needs a display, which may be a hidden one.
#[test]
#[ignore = "needs a homeserver, a display and tessera-widget"]
fn widget_window() {
    use std::io::{Read, Write};
    use tessera::backend::rooms::Action;
    // Says hello, asks for two rights, then reads the topic and sends a message.
    const PAGE: &str = r#"<!DOCTYPE html><title>Test</title><script>
const id = new URLSearchParams(location.search).get('widgetId');
let n = 0; const waiting = {};
const ask = (action, data) => new Promise(done => { const requestId = 'r' + n++; waiting[requestId] = done; window.parent.postMessage({ api: 'fromWidget', widgetId: id, requestId, action, data }, '*'); });
window.addEventListener('message', async e => { const m = e.data; if (!m || !m.api) return;
  if (m.api === 'fromWidget' && 'response' in m) { waiting[m.requestId]?.(m.response); return; }
  if (m.api !== 'toWidget' || 'response' in m) return;
  if (m.action === 'capabilities') { window.parent.postMessage({ ...m, response: { capabilities: ['org.matrix.msc2762.receive.state_event:m.room.topic', 'org.matrix.msc2762.send.event:m.room.message'] } }, '*'); return; }
  window.parent.postMessage({ ...m, response: {} }, '*');
  if (m.action === 'notify_capabilities') { const s = await ask('org.matrix.msc2876.read_events', { type: 'm.room.topic', state_key: true });
    await ask('send_event', { type: 'm.room.message', content: { msgtype: 'm.text', body: 'widget read: ' + s.events?.[0]?.content?.topic } });
    const r = await ask('send_event', { type: 'm.room.name', state_key: '', content: { name: 'Taken over' } });
    await ask('send_event', { type: 'm.room.message', content: { msgtype: 'm.text', body: 'forbidden: ' + !!r.error } }); } });
ask('content_loaded', {});
</script>"#;
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || for stream in server.incoming() {
        let mut stream = stream.unwrap();
        let _ = stream.read(&mut [0; 4096]);
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}", PAGE.len());
    });
    let root = std::env::temp_dir().join(format!("tessera-widget-{}", std::process::id()));
    let ann = sign_up(&root, &fresh("ann"));
    ann.send(Command::CreateRoom { name: "Board".into(), topic: "Beans".into(), encrypted: true, public: false, space: false, video: false });
    let room = wait(&ann, "the room", |s| s.rooms.iter().find(|r| r.name == "Board" && r.id == s.timeline.room).map(|r| r.id.clone()));
    ann.send(Command::Room { room: room.clone(), action: Action::AddWidget { name: "Helper".into(), url: format!("http://127.0.0.1:{port}/") } });
    let widget = wait(&ann, "the widget", |s| s.details.widgets.first().cloned());
    ann.send(Command::OpenWidget { room, widget });
    let ask = wait(&ann, "the question", |s| s.widget_ask.clone());
    assert!(ask.name == "Helper" && ask.wants.len() == 2, "{ask:?}");
    ann.send(Command::AnswerWidget(true));
    wait(&ann, "the widget's message", |s| find(s, "widget read: Beans").map(|_| ()));
    wait(&ann, "the refusal", |s| find(s, "forbidden: true").map(|_| ()));
    assert_eq!(ann.state().rooms[0].name, "Board");
    let _ = std::fs::remove_dir_all(root);
}

/// Messages that were never opened can still be found.
#[test]
#[ignore = "needs a homeserver"]
fn search_reaches_back() {
    let root = std::env::temp_dir().join(format!("tessera-search-{}", std::process::id()));
    let (ann, ben, room) = pair(&root, true, false);
    ben.send(Command::CreateRoom { name: "Elsewhere".into(), topic: String::new(), encrypted: true, public: false, space: false, video: false });
    wait(&ben, "another room", |s| s.rooms.iter().any(|r| r.name == "Elsewhere" && r.id == s.timeline.room).then_some(()));
    let old = say(&ann, "the pumpkin is hollow");
    for i in 0..80 { ann.send(Command::Send { text: format!("line {i}"), reply_to: None, thread: false }); }
    wait_for(&ann, 60, "many lines", |s| find(s, "line 79").filter(|m| m.delivery == Delivery::Sent).map(|_| ()));
    let dir = root.join("b");
    drop(ben);
    std::thread::sleep(Duration::from_secs(1));
    let ben = start(&dir);
    wait(&ben, "the room", |s| s.rooms.iter().any(|r| r.id == room).then_some(()));
    let mut asked = Instant::now() - Duration::from_secs(9);
    wait_for(&ben, 60, "the old message", |s| {
        if asked.elapsed() > Duration::from_secs(2) { asked = Instant::now(); ben.send(Command::Search { query: "pumpkin".into(), room: None }); }
        s.search.results.iter().any(|f| f.event_id == old).then_some(())
    });
    let _ = std::fs::remove_dir_all(root);
}

/// Another session is noticed and can be verified, what was being written outlives a restart, and earlier
/// versions of a message can be read.
#[test]
#[ignore = "needs a homeserver"]
fn sessions_drafts_and_versions() {
    let root = std::env::temp_dir().join(format!("tessera-sessions-{}", std::process::id()));
    let user = fresh("dora");
    let first = sign_up(&root.join("first"), &user);
    wait(&first, "trust in itself", |s| s.verified.then_some(()));
    first.send(Command::CreateRoom { name: "Notes".into(), topic: String::new(), encrypted: true, public: false, space: false, video: false });
    let room = wait(&first, "the room", |s| s.rooms.iter().find(|r| r.name == "Notes" && r.id == s.timeline.room && !s.timeline.loading).map(|r| r.id.clone()));
    let id = say(&first, "first words");
    first.send(Command::Edit { event_id: id.clone(), text: "better words".into(), thread: false });
    wait(&first, "the change", |s| find(s, "better words").filter(|m| m.edited).map(|_| ()));
    // The change is shown before the server has it, so the first answer may come too early.
    let versions = (0..20).find_map(|_| {
        first.send(Command::ClearHistory);
        wait(&first, "no versions", |s| s.history.is_none().then_some(()));
        first.send(Command::ShowHistory(id.clone()));
        let found = wait(&first, "the versions", |s| s.history.clone());
        if found.len() < 2 { std::thread::sleep(Duration::from_millis(200)); }
        (found.len() >= 2).then_some(found)
    }).expect("both versions");
    assert_eq!(versions.iter().map(|v| v.1.as_str()).collect::<Vec<_>>(), ["first words", "better words"]);
    first.send(Command::ClearHistory);
    first.send(Command::Draft { room: room.clone(), text: "half a thought".into() });
    std::thread::sleep(Duration::from_millis(500));

    let second = sign_in(&root.join("second"), &user);
    let other = second.state().me.device_id.clone();
    wait(&first, "the warning", |s| s.new_devices.iter().any(|d| d.id == other).then_some(()));
    first.send(Command::VerifySession(other.clone()));
    wait(&second, "the request", |s| s.verify.as_ref().filter(|v| v.stage == Stage::Asked).map(|_| ()));
    second.send(Command::AcceptVerification);
    let emoji = |s: &State| s.verify.as_ref().and_then(|v| if let Stage::Compare(e) = &v.stage { Some(e.clone()) } else { None });
    let (a, b) = (wait(&first, "emoji", emoji), wait(&second, "emoji", emoji));
    assert!(a == b && a.len() == 7);
    first.send(Command::CompareResult(true));
    second.send(Command::CompareResult(true));
    wait(&second, "trust", |s| s.verified.then_some(()));
    wait(&first, "no more warning", |s| s.new_devices.is_empty().then_some(()));
    no_errors(&[&first, &second]);
    drop(first);
    drop(second);

    let again = start(&root.join("first"));
    wait(&again, "the kept session", |s| (s.screen == Screen::Main && s.rooms.iter().any(|r| r.id == room)).then_some(()));
    again.send(Command::OpenRoom(room.clone()));
    wait(&again, "the draft", |s| (s.timeline.room == room && s.timeline.draft.as_deref() == Some("half a thought")).then_some(()));
    assert!(again.state().new_devices.is_empty());
    let _ = std::fs::remove_dir_all(root);
}

/// Someone whose identity is replaced is pointed out, first when it was only known, then when it was verified.
#[test]
#[ignore = "needs a homeserver"]
fn replaced_identities() {
    use tessera::backend::account::Action;
    let root = std::env::temp_dir().join(format!("tessera-identity-{}", std::process::id()));
    let (ann, ben, room) = pair(&root, true, true);
    let (a, b) = (ann.state().me.user_id.clone(), ben.state().me.user_id.clone());
    wait(&ann, "the chat", |s| (s.timeline.room == room && !s.timeline.loading).then_some(()));
    say(&ann, "hello");
    wait(&ben, "hello", |s| find(s, "hello").map(|_| ()));
    let password = format!("test-pass-{}", b.trim_start_matches('@').split(':').next().unwrap());
    let reset = || {
        ben.send(Command::ClearNotice);
        wait(&ben, "no notice", |s| s.notice.is_none().then_some(()));
        ben.send(Command::Account(Action::ResetIdentity { password: password.clone() }));
        wait(&ben, "a new identity", |s| s.notice.clone());
    };
    reset();
    wait(&ann, "the first change", |s| s.changed.iter().find(|c| c.user_id == b).filter(|c| !c.verified).map(|_| ()));
    ann.send(Command::AcceptIdentity(b.clone()));
    wait(&ann, "going on", |s| s.changed.is_empty().then_some(()));

    ann.send(Command::Verify(Some(b.clone())));
    wait(&ben, "the request", |s| s.verify.as_ref().filter(|v| v.stage == Stage::Asked).map(|_| ()));
    ben.send(Command::AcceptVerification);
    let emoji = |s: &State| s.verify.as_ref().and_then(|v| if let Stage::Compare(e) = &v.stage { Some(e.clone()) } else { None });
    assert_eq!(wait(&ann, "emoji", emoji), wait(&ben, "emoji", emoji));
    ann.send(Command::CompareResult(true));
    ben.send(Command::CompareResult(true));
    for who in [&ann, &ben] { wait(who, "the end of it", |s| s.verify.as_ref().filter(|v| matches!(v.stage, Stage::Done)).map(|_| ())); who.send(Command::CloseVerification); }
    reset();
    wait(&ann, "the second change", |s| s.changed.iter().find(|c| c.user_id == b).filter(|c| c.verified).map(|_| ()));
    ann.send(Command::AcceptIdentity(b.clone()));
    wait(&ann, "going on again", |s| s.changed.is_empty().then_some(()));
    say(&ann, "still here");
    wait(&ben, "still here", |s| find(s, "still here").map(|_| ()));
    assert_ne!(a, b);
    let _ = std::fs::remove_dir_all(root);
}

/// `TESSERA_TEST_SHORT_HS` is a homeserver whose `session_lifetime` is a few seconds.
#[test]
#[ignore = "needs a homeserver with short sessions"]
fn signing_in_again() {
    unsafe { std::env::set_var("TESSERA_TEST_HS", std::env::var("TESSERA_TEST_SHORT_HS").expect("TESSERA_TEST_SHORT_HS")); }
    let root = std::env::temp_dir().join(format!("tessera-again-{}", std::process::id()));
    let user = fresh("dora");
    let who = sign_up(&root, &user);
    let device = who.state().me.device_id.clone();
    who.send(Command::CreateRoom { name: "Notes".into(), topic: String::new(), encrypted: true, public: false, space: false, video: false });
    wait(&who, "the room", |s| s.rooms.iter().find(|r| r.name == "Notes" && r.id == s.timeline.room && !s.timeline.loading).map(|_| ()));
    say(&who, "kept words");
    let room = who.state().timeline.room.clone();
    wait_for(&who, 50, "the question", |s| s.locked.then_some(()));
    who.send(Command::SignInAgain("wrong".into()));
    wait(&who, "a refusal", |s| s.error.clone());
    who.send(Command::SignInAgain(format!("test-pass-{user}")));
    wait(&who, "being back", |s| (!s.locked && s.screen == Screen::Main && s.connection == Connection::Online).then_some(()));
    assert_eq!(who.state().me.device_id, device);
    who.send(Command::OpenRoom(room));
    wait(&who, "the message and its keys", |s| find(s, "kept words").map(|_| ()));
    let _ = std::fs::remove_dir_all(root);
}

/// People's pictures: in the list of conversations, among the members and next to what they wrote.
#[test]
#[ignore = "needs a homeserver"]
fn faces_of_people() {
    let root = std::env::temp_dir().join(format!("tessera-faces-{}", std::process::id()));
    let (ann, ben, room) = pair(&root, true, true);
    let path = root.join("face.png");
    image::RgbaImage::from_fn(300, 300, |x, y| image::Rgba([x as u8, y as u8, 90, 255])).save(&path).unwrap();
    ann.send(Command::Account(tessera::backend::account::Action::SetPicture(Some(path))));
    let face = wait(&ann, "the own picture", |s| s.me.avatar.clone());
    say(&ann, "do you see me");
    wait(&ben, "the message", |s| find(s, "do you see me").map(|_| ()));
    wait(&ben, "the face among the members", |s| s.members.iter().any(|m| m.avatar.as_ref() == Some(&face)).then_some(()));
    wait(&ben, "the face next to the message", |s| find(s, "do you see me").filter(|m| m.sender_avatar.as_ref() == Some(&face)).map(|_| ()));
    // Nobody gave the conversation a picture, so it has the one of the other person.
    wait(&ben, "the face in the list", |s| s.rooms.iter().any(|r| r.id == room && s.face(r) == Some(face.as_str())).then_some(()));
    // One that failed, as without a connection, is tried again.
    ben.send(Command::LoadPicture { source: "mxc://nowhere.invalid/nothing".into(), size: 128 });
    ben.send(Command::LoadPicture { source: face.clone(), size: 128 });
    wait(&ben, "the picture itself", |s| matches!(s.pictures.get(&*picture_key(&face, 128)), Some(Picture::Ready(_))).then_some(()));
    drop(ben);
    std::thread::sleep(Duration::from_secs(1));
    let ben = start(&root.join("b"));
    wait(&ben, "the face in the list after a restart", |s| s.rooms.iter().any(|r| r.id == room && s.face(r) == Some(face.as_str())).then_some(()));
    no_errors(&[&ann, &ben]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
#[ignore = "needs a homeserver"]
fn who_is_around_verified_and_was_in_a_call() {
    let root = std::env::temp_dir().join(format!("tessera-around-{}", std::process::id()));
    let (ann, ben, room) = pair(&root, true, true);
    let (a, b) = (ann.state().me.user_id.clone(), ben.state().me.user_id.clone());
    wait(&ann, "the one she talks to", |s| s.rooms.iter().any(|r| r.id == room && r.partner.as_ref() == Some(&b)).then_some(()));

    // Only who looks at the window is around.
    ben.send(Command::Account(tessera::backend::account::Action::Status("Digging".into())));
    ben.set_focused(true);
    wait_for(&ann, 80, "ben being online", |s| s.presence.get(&b).filter(|p| p.state == Around::Online && p.said == "Digging").map(|_| ()));

    assert!(!ann.state().trusted.contains(&b));
    ann.send(Command::Verify(Some(b.clone())));
    wait(&ben, "the request", |s| s.verify.as_ref().filter(|v| v.stage == Stage::Asked).map(|_| ()));
    ben.send(Command::AcceptVerification);
    let pictures = |s: &State| s.verify.as_ref().and_then(|v| if let Stage::Compare(e) = &v.stage { Some(e.clone()) } else { None });
    assert_eq!(wait(&ann, "pictures", pictures), wait(&ben, "pictures", pictures));
    ann.send(Command::CompareResult(true));
    ben.send(Command::CompareResult(true));
    wait(&ann, "the badge for ben", |s| s.trusted.contains(&b).then_some(()));
    wait(&ben, "the badge for ann", |s| s.trusted.contains(&a).then_some(()));

    // What a group call leaves behind in the room, without the call itself.
    use tessera::call::signal;
    let event = |who: &Backend, kind: &str, key: Option<String>, content: serde_json::Value| who.send(Command::Room { room: room.clone(), action: tessera::backend::rooms::Action::SendRaw { kind: kind.into(), state_key: key, content: content.to_string() } });
    let state = |who: &Backend, on: bool| {
        let me = who.state().me.clone();
        let content = if on { signal::membership(&me.device_id, "id", &("https://sfu.test".into(), None), &room, signal::EXPIRY_MS, None, true) } else { serde_json::json!({}) };
        event(who, signal::MEMBER_EVENT, Some(format!("_{}_{}_m.call", me.user_id, me.device_id)), content);
    };
    state(&ann, true);
    let any = body(&ann.state(), |m| m.event_id.clone()).unwrap();
    event(&ann, signal::NOTIFY_EVENT, None, signal::ring(&any, false, true, now_ms()));
    let call = |s: &State| s.calls.values().find(|c| !c.direct).cloned();
    wait(&ben, "a call going on", |s| call(s).filter(|c| c.outcome == Outcome::Running && c.video));
    state(&ben, true);
    wait(&ben, "both in it", |s| call(s).filter(|c| c.people.len() == 2));
    std::thread::sleep(Duration::from_secs(3));
    state(&ann, false);
    state(&ben, false);
    for me in [&ann, &ben] {
        wait(me, "how long it took", |s| call(s).filter(|c| c.outcome == Outcome::Over && (2_000..20_000).contains(&c.length_ms)));
        wait(me, "the call in the conversation", |s| body(s, |m| matches!(m.body, Body::Call { video: true }).then_some(())));
    }
    no_errors(&[&ann, &ben]);
    let _ = std::fs::remove_dir_all(root);
}

/// Threads with news are listed whatever room is open, a room can go back to the usual notifications, and the lobby shows the camera.
#[test]
#[ignore = "needs a homeserver"]
fn threads_of_all_rooms_levels_and_the_lobby() {
    let root = std::env::temp_dir().join(format!("tessera-fresh-{}", std::process::id()));
    let (ann, ben, room) = pair(&root, true, false);
    let (mine, other) = (say(&ann, "who waters the beans"), say(&ben, "seeds to swap"));
    wait(&ann, "ben's message", |s| find(s, "seeds to swap").map(|_| ()));
    // Ann is somewhere else while Ben answers.
    ann.send(Command::CreateRoom { name: "Elsewhere".into(), topic: String::new(), encrypted: false, public: false, space: false, video: false });
    wait(&ann, "another room", |s| (!s.timeline.room.is_empty() && s.timeline.room != room).then_some(()));
    let answer = |to: &str, text: &str| {
        ben.send(Command::OpenThread(to.into()));
        wait(&ben, "the thread", |s| s.thread.as_ref().filter(|t| t.0 == to && !t.1.loading).map(|_| ()));
        ben.send(Command::Send { text: text.into(), reply_to: None, thread: true });
        wait(&ben, "the answer", |s| s.thread.as_ref().filter(|t| t.1.rows.iter().any(|r| matches!(r, Row::Message(m) if m.delivery == Delivery::Sent && matches!(&m.body, Body::Text { plain, .. } if plain == text)))).map(|_| ()));
    };
    answer(&mine, "I do");
    answer(&mine, "every evening");
    answer(&other, "tomatoes too");
    let found = wait(&ann, "both threads", |s| (s.fresh_threads.len() == 2 && s.fresh_threads.iter().any(|t| t.count == 2)).then(|| s.fresh_threads.clone()));
    let of = |id: &str| found.iter().find(|t| t.root == id).unwrap();
    assert_eq!((of(&mine).mine, of(&mine).text.as_str(), of(&mine).room == room, of(&mine).mentions), (true, "who waters the beans", true, 0));
    assert_eq!((of(&other).mine, of(&other).text.as_str(), of(&other).count), (false, "seeds to swap", 1));
    assert!(of(&mine).time_ms > 0 && !of(&other).sender.is_empty());
    assert!(ben.state().fresh_threads.is_empty(), "one's own answers aren't news");

    // Reading one takes it off the list.
    ann.send(Command::OpenRoom(room.clone()));
    ann.send(Command::OpenThread(mine.clone()));
    wait(&ann, "the answers", |s| s.thread.as_ref().filter(|t| t.0 == mine && t.1.rows.iter().any(|r| matches!(r, Row::Message(m) if matches!(&m.body, Body::Text { plain, .. } if plain == "every evening")))).map(|_| ()));
    ann.send(Command::MarkRead { thread: true });
    wait(&ann, "one thread left", |s| (s.fresh_threads.len() == 1 && s.fresh_threads[0].root == other).then_some(()));

    for level in [Some(Notify::Nothing), Some(Notify::Mentions), None] {
        ann.send(Command::SetNotify { room: room.clone(), level });
        wait(&ann, "the level", |s| s.rooms.iter().any(|r| r.id == room && r.notify == level && r.muted == (level == Some(Notify::Nothing))).then_some(()));
        // It has to outlast what comes back from the server.
        std::thread::sleep(Duration::from_secs(2));
        assert!(ann.state().rooms.iter().any(|r| r.id == room && r.notify == level), "{level:?}");
    }

    ann.send(Command::Preview(true));
    wait(&ann, "the camera", |s| matches!(s.preview, Preview::Seen(_)).then_some(()));
    ann.send(Command::Preview(false));
    wait(&ann, "no camera", |s| matches!(s.preview, Preview::Off).then_some(()));
    std::thread::sleep(Duration::from_millis(300));
    assert!(matches!(ann.state().preview, Preview::Off));
    no_errors(&[&ann, &ben]);

    // It is all known again after a new start.
    drop(ann);
    std::thread::sleep(Duration::from_secs(1));
    let ann = start(&root.join("a"));
    wait(&ann, "the thread after a new start", |s| (s.fresh_threads.len() == 1 && s.fresh_threads[0].root == other).then_some(()));
    let _ = std::fs::remove_dir_all(root);
}

/// A file shows how far it is while it is sent, and nothing else waits for it. One can stop it, and send it again when that failed.
/// `TESSERA_TEST_HS` has to be behind something that slows uploads down to about 3 MB per second.
/// The system takes several megabytes at once from a program on the same computer, so the file is larger than that.
#[test]
#[ignore = "needs a homeserver behind a slow line"]
fn files_on_their_way() {
    let root = std::env::temp_dir().join(format!("tessera-uploads-{}", std::process::id()));
    for encrypted in [true, false] {
        let (ann, ben, _) = pair(&root.join(encrypted.to_string()), encrypted, false);
        let make = |name: &str, size: usize| { let path = root.join(name); std::fs::write(&path, vec![7u8; size]).unwrap(); path };
        let send = |path: &std::path::PathBuf, thread| ann.send(Command::Compose { action: tessera::backend::compose::Action::File { path: path.clone(), caption: String::new(), clean: true }, reply_to: None, thread });
        let named = |s: &State, name: &str| s.timeline.rows.iter().any(|r| matches!(r, Row::Message(m) if matches!(&m.body, Body::Media { media, .. } if media.name == name)));
        let big = make("big.bin", 12_000_000);
        send(&big, false);
        // Seen at once, and then again and again further along.
        wait_for(&ann, 2, "the upload", |s| (s.uploads.len() == 1).then_some(()));
        let (mut steps, mut said) = (Vec::new(), false);
        ann.send(Command::Send { text: "meanwhile".into(), reply_to: None, thread: false });
        // Never both, and never neither.
        wait_for(&ann, 60, "the message", |s| {
            let up = s.uploads.first();
            if let Some(u) = up.filter(|u| u.total > 0) && steps.last() != Some(&u.sent) { steps.push(u.sent); }
            assert!(up.is_some() != named(s, "big.bin"), "{:?}", s.uploads);
            said |= up.is_some_and(|u| u.event_id.is_none()) && find(s, "meanwhile").is_some_and(|m| m.delivery == Delivery::Sent);
            up.is_none().then_some(())
        });
        assert!(steps.len() > 5 && steps.is_sorted(), "{steps:?}");
        assert!(said, "the text waited for the file");
        wait(&ben, "the file", |s| named(s, "big.bin").then_some(()));
        // Stopped.
        send(&big, false);
        let id = wait(&ann, "some of it", |s| s.uploads.first().filter(|u| u.sent > 100_000).map(|u| u.id));
        ann.send(Command::StopUpload(id));
        wait(&ann, "nothing", |s| s.uploads.is_empty().then_some(()));
        // Failed, and sent again.
        let gone = root.join("later.txt");
        let _ = std::fs::remove_file(&gone);
        send(&gone, false);
        let id = wait(&ann, "the failure", |s| s.uploads.first().filter(|u| u.error.is_some()).map(|u| u.id));
        assert_eq!(ann.state().error, None);
        make("later.txt", 1_000);
        ann.send(Command::RetryUpload(id));
        wait(&ben, "the second attempt", |s| named(s, "later.txt").then_some(()));
        wait(&ann, "nothing left", |s| s.uploads.is_empty().then_some(()));
        // In a thread it stays there.
        let first = wait(&ann, "the message", |s| find(s, "meanwhile").and_then(|m| m.event_id.clone()));
        ann.send(Command::OpenThread(first.clone()));
        wait(&ann, "the thread", |s| s.thread.as_ref().filter(|t| !t.1.loading).map(|_| ()));
        send(&make("inside.txt", 1_000), true);
        wait(&ann, "the file in the thread", |s| s.thread.as_ref().filter(|t| t.1.rows.iter().any(|r| matches!(r, Row::Message(m) if matches!(&m.body, Body::Media { media, .. } if media.name == "inside.txt")))).map(|_| ()));
        wait(&ben, "the thread's summary", |s| find(s, "meanwhile").filter(|m| m.thread_replies == 1).map(|_| ()));
        assert!(!named(&ann.state(), "inside.txt") && !named(&ben.state(), "inside.txt"));
        // Two seconds are enough for a second copy to come.
        std::thread::sleep(Duration::from_secs(2));
        let count = ben.state().timeline.rows.iter().filter(|r| matches!(r, Row::Message(m) if matches!(&m.body, Body::Media { media, .. } if media.name == "big.bin"))).count();
        assert_eq!(count, 1, "the stopped one came anyway");
    }
    let _ = std::fs::remove_dir_all(root);
}
