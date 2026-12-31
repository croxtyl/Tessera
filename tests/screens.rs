//! Renders real screens without a window or a server. Set `TESSERA_SHOTS` to a
//! folder to keep the images.
#![cfg(not(windows))]
use egui_kittest::{Harness, kittest::{NodeT, Queryable}};
use std::{cell::RefCell, rc::Rc};
use tessera::{backend::Command, model::*, ui::{Interface, theme}};

const T: u64 = 1_790_000_000_000;

fn text(plain: &str) -> Body { Body::Text { plain: plain.into(), html: None, emote: false, notice: false } }

fn message(n: u64, who: &str, body: Body) -> Message {
    Message {
        key: n.to_string(), event_id: Some(format!("$event{n}")), sender: format!("@{}:x", who.to_lowercase()), sender_name: who.into(), sender_avatar: None,
        time_ms: T + n * 60_000, body, sort: Sort::Usual, note: None, effect: None, mine: who == "Mira", editable: who == "Mira", edited: false, highlighted: false, reply: None, thread_root: None,
        thread_replies: 0, link: None, reactions: vec![], read_by: vec![], delivery: Delivery::Sent, warning: None,
    }
}

fn sample() -> State {
    let room = |id: &str, name: &str, preview: &str, unread, mentions| RoomRow {
        id: id.into(), name: name.into(), preview: preview.into(), unread, mentions, time_ms: T, members: 12, encrypted: true, ..RoomRow::default()
    };
    let mut rooms = vec![
        room("!garden", "Garden plans", "Jonas: The seedlings arrived", 0, 0),
        room("!jonas", "Jonas", "You: See you at six", 3, 0),
        room("!climb", "Climbing on Thursdays, all levels welcome", "Ada: Who is bringing the rope?", 14, 2),
        room("!call", "Standup", "", 0, 0),
        room("!space", "Allotment", "", 0, 0),
    ];
    rooms[1].direct = true;
    rooms[3].in_call = vec!["@ada:x".into(), "@jonas:x".into()];
    rooms[4].is_space = true;
    let mut first = message(1, "Jonas", text("The seedlings arrived this morning. Tomatoes, beans and far too much basil 🌱"));
    first.reactions = vec![Reaction { key: "🎉".into(), count: 3, mine: true, who: vec![] }];
    first.thread_replies = 4;
    let mut answer = message(4, "Mira", text("I can take the basil. Does Saturday work for planting?"));
    answer.reply = Some(Reply { event_id: "$event1".into(), sender: "Jonas".into(), text: "The seedlings arrived this morning.".into() });
    answer.edited = true;
    answer.read_by = vec!["@jonas:x".into()];
    let mut mention = message(6, "Ada", text("Mira, Saturday is good. 你好 to everyone new here"));
    mention.highlighted = true;
    let poll = Body::Poll(Poll { question: "Where do the beans go?".into(), max: 1, closed: false, secret: false, answers: vec![
        PollAnswer { id: "a".into(), text: "By the fence".into(), votes: 3, mine: true }, PollAnswer { id: "b".into(), text: "Next to the shed".into(), votes: 1, mine: false },
    ] });
    let photo = Body::Media { media: Media { kind: Attachment::Image, source: String::new(), name: "seedlings.jpg".into(), mime: "image/jpeg".into(), size: 2_400_000, width: 0, height: 0, duration_ms: 0, waveform: vec![], thumbnail: None }, caption: None };
    let rows = [Row::Start, Row::Day(T)].into_iter().chain(
        [first, message(2, "Jonas", photo), message(3, "Ada", Body::Status("Ada joined".into())), answer, message(5, "Ada", poll)].map(|m| Row::Message(Box::new(m)))
    ).chain([Row::Unread, Row::Message(Box::new(mention))]).collect();
    let person = |id: &str, name: &str, power| MemberRow { user_id: id.into(), name: name.into(), power, ..MemberRow::default() };
    State {
        members: vec![person("@mira:x", "Mira", 100), person("@ada:x", "Ada", 0), person("@jonas:x", "Jonas", 50)],
        screen: Screen::Main, connection: Connection::Online, rooms,
        me: Profile { user_id: "@mira:x".into(), name: "Mira".into(), ..Profile::default() },
        timeline: Timeline { room: "!garden".into(), rows, at_start: true, typing: vec!["Jonas".into()], ..Timeline::default() },
        ..State::default()
    }
}

type Sent = Rc<RefCell<Vec<Command>>>;

fn open(state: State, theme_choice: egui::Theme) -> (Harness<'static>, Sent) { follow(Rc::new(RefCell::new(state)), theme_choice) }

/// As [`open`], with a state that can change later.
fn follow(state: Rc<RefCell<State>>, theme_choice: egui::Theme) -> (Harness<'static>, Sent) { window(state, theme_choice, 1.0) }

fn window(state: Rc<RefCell<State>>, theme_choice: egui::Theme, scale: f32) -> (Harness<'static>, Sent) {
    // The words looked for below are English, whatever this computer speaks.
    state.borrow_mut().settings.language = "en".into();
    state.borrow_mut().settings.look = if theme_choice == egui::Theme::Dark { tessera::settings::Look::Dark } else { tessera::settings::Look::Light };
    let sent = Sent::default();
    let (log, mut interface, mut ready) = (sent.clone(), Interface::new(), false);
    let mut harness = Harness::builder().with_size([1180.0, 760.0]).with_pixels_per_point(scale).with_theme(theme_choice).allow_missing_glyphs().build_ui(move |ui| {
        if !ready { theme::install(ui.ctx()); ui.ctx().set_font_providers(vec![std::sync::Arc::new(egui_system_font_provider::SystemFontProvider::new()), std::sync::Arc::new(theme::any_font)]); ready = true; return; }
        log.borrow_mut().extend(interface.show(ui, &state.borrow()));
    });
    harness.run_steps(20);
    (harness, sent)
}

/// Goes there as a user does, through what is known about the room.
fn room_settings(h: &mut Harness) {
    h.get_by_label("Room info").click();
    h.run_steps(3);
    shot(h, "room-info.png");
    h.get_by_label("Settings").click_accesskit();
    h.run_steps(3);
}

fn shot(harness: &mut Harness, name: &str) {
    if let Some(dir) = std::env::var_os("TESSERA_SHOTS") {
        harness.render().expect("render").save(std::path::Path::new(&dir).join(name)).expect("save");
    }
}

#[test]
fn conversation_in_both_themes() {
    for (theme, name) in [(egui::Theme::Dark, "dark.png"), (egui::Theme::Light, "light.png")] {
        let (mut h, _) = open(sample(), theme);
        h.get_by_label_contains("Saturday work for planting");
        h.get_by_label("Jonas is typing…");
        shot(&mut h, name);
    }
}

#[test]
fn enter_sends_and_clears_the_composer() {
    let (mut h, sent) = open(sample(), egui::Theme::Dark);
    h.run_steps(1);
    h.get_all_by_role(egui::accesskit::Role::MultilineTextInput).next().unwrap().focus();
    h.run_steps(2);
    h.event(egui::Event::Text("Hello there".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let sent = sent.borrow();
    let texts: Vec<_> = sent.iter().filter_map(|c| if let Command::Send { text, thread: false, reply_to: None } = c { Some(text.as_str()) } else { None }).collect();
    assert_eq!(texts, ["Hello there"], "{sent:?}");
}

#[test]
fn shift_and_enter_begin_a_new_line() {
    for enter_sends in [true, false] {
        let mut state = sample();
        state.settings.enter_sends = enter_sends;
        let (mut h, sent) = open(state, egui::Theme::Dark);
        write(&mut h, "one");
        h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
        h.run_steps(2);
        write(&mut h, "two @jo");
        // Not even while something is suggested.
        h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
        h.run_steps(2);
        write(&mut h, "three");
        assert!(!sent.borrow().iter().any(|c| matches!(c, Command::Send { .. })), "{:?}", sent.borrow());
        shot(&mut h, "lines.png");
        h.key_press_modifiers(if enter_sends { egui::Modifiers::NONE } else { egui::Modifiers::COMMAND }, egui::Key::Enter);
        h.run_steps(3);
        assert!(sent.borrow().iter().any(|c| matches!(c, Command::Send { text, .. } if text == "one\ntwo @jo\nthree")), "{:?}", sent.borrow());
    }
}

/// Turns the wheel until the oldest messages are there.
fn far_up(h: &mut Harness, newest: &str) {
    h.get_by_label_contains(newest).hover();
    for _ in 0..3 { h.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, 1.0e6), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }); h.run_steps(20); }
    assert!(h.query_by_label_contains(newest).is_none());
}

#[test]
fn what_was_sent_comes_into_sight() {
    let mut state = sample();
    state.timeline.rows = (0..300).map(|n| Row::Message(Box::new(message(n, "Ada", text(&format!("line {n}.")))))).collect();
    let state = Rc::new(RefCell::new(state));
    let (mut h, _) = follow(state.clone(), egui::Theme::Dark);
    h.run_steps(4);
    let add = |n: u64, who: &str, words: String, delivery| { let mut m = message(n, who, text(&words)); m.delivery = delivery; state.borrow_mut().timeline.rows.push(Row::Message(Box::new(m))); };
    // What others write doesn't take the user away from what they read.
    far_up(&mut h, "line 299.");
    add(300, "Ada", "from Ada".into(), Delivery::Sent);
    h.run_steps(20);
    assert!(h.query_by_label_contains("from Ada").is_none());
    // Something long that didn't go through the message box, like a file or a poll.
    add(301, "Mira", format!("mine {}the end", "and a lot more\n".repeat(8)), Delivery::Sending);
    h.run_steps(6);
    assert!(h.query_by_label_contains("the end").is_some());
    // From there on the view follows.
    for n in 302..320 { add(n, "Ada", format!("later {n}."), Delivery::Sent); h.run_steps(2); }
    assert!(h.query_by_label_contains("later 319.").is_some());
    // Written here, and at the server before it was drawn. The answer takes longer than the way down.
    far_up(&mut h, "later 319.");
    write(&mut h, "quick");
    h.key_press(egui::Key::Enter);
    h.run_steps(60);
    add(320, "Mira", "quick one".into(), Delivery::Sent);
    h.run_steps(6);
    assert!(h.query_by_label_contains("quick one").is_some());
    // Not for those who don't want it.
    state.borrow_mut().settings.view.newest_after_sending = false;
    far_up(&mut h, "quick one");
    add(321, "Mira", "unseen".into(), Delivery::Sending);
    h.run_steps(20);
    assert!(h.query_by_label_contains("unseen").is_none());
}

#[test]
fn sending_among_older_messages_leads_to_the_newest() {
    let mut state = sample();
    state.timeline.focus = Some("$event1".into());
    let (mut h, sent) = open(state, egui::Theme::Dark);
    write(&mut h, "hello");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let sent = sent.borrow();
    let at = |f: &dyn Fn(&Command) -> bool| sent.iter().position(f);
    let (said, opened) = (at(&|c| matches!(c, Command::Send { .. })), at(&|c| matches!(c, Command::OpenRoom(r) if r == "!garden")));
    assert!(said.is_some() && said < opened, "{sent:?}");
}

#[test]
fn pictures_are_kept_by_the_graphics_card_alone() {
    let mut state = sample();
    state.rooms[1].avatar = Some("mxc://x/jonas".into());
    let key = "mxc://x/jonas";
    state.pictures.insert(key.into(), Picture::Ready(std::sync::Arc::new(Frame::new(1, 4, 4, vec![200; 64]))));
    let state = Rc::new(RefCell::new(state));
    let (mut h, sent) = follow(state.clone(), egui::Theme::Dark);
    h.run_steps(3);
    state.borrow_mut().release(&[key.to_owned(), "gone".to_owned()]);
    assert!(matches!(&state.borrow().pictures[key], Picture::Drawn(f) if f.pixels.is_empty() && f.width == 4));
    h.run_steps(3);
    let asked = |sent: &Sent| sent.borrow().iter().any(|c| matches!(c, Command::LoadPicture { source, .. } if source == key));
    assert!(!asked(&sent));
    // A new window has none of them and asks again.
    let (mut h, sent) = follow(state, egui::Theme::Dark);
    h.run_steps(3);
    assert!(asked(&sent));
}

#[test]
fn choosing_a_room_opens_it() {
    let (mut h, sent) = open(sample(), egui::Theme::Dark);
    h.get_by_label("Standup").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::OpenRoom(id) if id == "!call")));
}

#[test]
fn sign_in_screen() {
    let (mut h, _) = open(State { screen: Screen::SignedOut, ..State::default() }, egui::Theme::Dark);
    h.get_by_label("Password");
    shot(&mut h, "sign-in.png");
}

#[test]
fn call_and_verification() {
    let mut state = sample();
    let frame = Frame::new(1, 64, 36, (0..64 * 36).flat_map(|i| [(i % 64 * 4) as u8, 120, 160, 255]).collect());
    let caller = |user: &str| Caller { user_id: user.into(), device_id: "D".into(), connected: true, ..Caller::default() };
    state.call = Some(Call { room: "!garden".into(), connected: true, mic: true, camera: false, sharing: false, encrypted: true, people: vec![
        Caller { speaking: true, hand: true, video: Some(std::sync::Arc::new(frame)), ..caller("@jonas:x") }, Caller { muted: true, reaction: Some("🎉".into()), ..caller("@ada:x") }, caller("@mira:x"),
    ], ..Call::default() });
    let (mut h, sent) = open(state.clone(), egui::Theme::Dark);
    shot(&mut h, "call.png");
    h.get_by_label("Leave call").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::LeaveCall)));
    state.call = None;
    state.verify = Some(Verify { who: "your other session".into(), stage: Stage::Compare([("🐶", "Dog"), ("🔑", "Key"), ("🎸", "Guitar"), ("🌵", "Cactus"), ("🚀", "Rocket"), ("🍕", "Pizza"), ("⚓", "Anchor")].map(|(a, b)| (a.into(), b.into())).to_vec()) });
    let (mut h, sent) = open(state, egui::Theme::Light);
    shot(&mut h, "verify.png");
    h.get_by_label("They match").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::CompareResult(true))));
}

#[test]
fn formatted_messages() {
    let mut state = sample();
    let html = "<p>Plan for <strong>Saturday</strong>, see <a href=\"https://example.org\">the list</a>:</p><ol><li>Dig</li><li>Water <em>gently</em></li></ol><blockquote>Bring gloves</blockquote><pre><code>let beans = 40;</code></pre>";
    let body = Body::Text { plain: "x".into(), html: Some(html.into()), emote: false, notice: false };
    state.timeline.rows = vec![Row::Message(Box::new(message(1, "Ada", body)))];
    let (mut h, _) = open(state, egui::Theme::Dark);
    h.get_by_label("the list");
    h.get_by_label("let beans = 40;");
    shot(&mut h, "rich.png");
}

#[test]
fn ringing_and_room_dialogs() {
    let mut state = sample();
    state.rooms.iter_mut().find(|r| r.id == "!garden").unwrap().in_call = vec!["@jonas:x".into()];
    state.ringing = Some(Ring { direct: false, room: "!garden".into(), event_id: "$ring".into(), caller: "Jonas".into(), video: true });
    state.directory = vec![Listed { address: "#rust:example.org".into(), name: "Rust".into(), topic: "Everything about the language".into(), members: 4210, ..Listed::default() }, Listed { address: "#tea:example.org".into(), name: "Tea".into(), topic: String::new(), members: 1, ..Listed::default() }];
    let (mut h, sent) = open(state.clone(), egui::Theme::Dark);
    shot(&mut h, "ringing.png");
    h.get_by_label("Decline").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::DeclineCall)));
    room_settings(&mut h);
    shot(&mut h, "room-settings.png");
    h.get_by_label("Notifications").click();
    h.run_steps(2);
    h.get_by_label("Mentions and keywords").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::SetNotify { level: Some(Notify::Mentions), .. })));
    shot(&mut h, "room-notifications.png");
    h.get_by_label("Match default setting").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::SetNotify { level: None, .. })));

    // Once the caller has gone there is nothing left to answer.
    state.rooms.iter_mut().for_each(|r| r.in_call.clear());
    let (mut h, _) = open(state, egui::Theme::Light);
    assert!(h.query_by_label("Decline").is_none());
    h.get_by_label("New conversation").click();
    h.run_steps(2);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.get_by_label("Explore rooms").click();
    h.run_steps(3);
    shot(&mut h, "directory.png");
    h.get_by_label("4210 members  Everything about the language");
}

fn write(h: &mut Harness, text: &str) {
    h.get_all_by_role(egui::accesskit::Role::MultilineTextInput).next().unwrap().focus();
    h.run_steps(2);
    h.event(egui::Event::Text(text.into()));
    h.run_steps(3);
}

#[test]
fn suggestions_complete_names_and_commands() {
    let (mut h, sent) = open(sample(), egui::Theme::Dark);
    write(&mut h, "Hi @jo");
    shot(&mut h, "mention.png");
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Send { text, .. } if text == "Hi [Jonas](https://matrix.to/#/@jonas:x)")), "{:?}", sent.borrow());
    write(&mut h, "/topic Beans");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::SetRoomTopic { topic, .. } if topic == "Beans")), "{:?}", sent.borrow());
    write(&mut h, "/he");
    h.key_press(egui::Key::Tab);
    h.run_steps(2);
    shot(&mut h, "commands.png");
}

#[test]
fn settings_pages() {
    use tessera::{backend::account, settings::Look};
    let mut state = sample();
    state.verified = true;
    state.recovery = Recovery::Enabled;
    state.account = Account { password: true, ignored: vec!["@spam:x".into()], keywords: vec!["compost".into()], rules: account::RULES.iter().map(|r| (r.0.to_owned(), true)).collect(), ..Account::default() };
    state.devices = vec![Device { id: "MIRA1".into(), name: "Tessera on Linux".into(), verified: true, current: true, ..Device::default() }, Device { id: "OLD".into(), name: "Old phone".into(), seen_ms: T, ..Device::default() }];
    let (mut h, sent) = open(state, egui::Theme::Dark);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run_steps(3);
    for (page, marker) in [("Account", "Save name"), ("Sessions", "Old phone"), ("Appearance", "Show compact text and messages"), ("Notifications", "compost"), ("Preferences", "Check spelling"), ("Keyboard", "Jump to room search"), ("Sidebar", "Show all rooms"), ("Voice & Video", "Microphone"), ("Security & Privacy", "Ignored people"), ("Encryption", "Export keys"), ("Labs", "Developer mode"), ("Help & About", "Source code")] {
        h.get_all_by_label(page).next().unwrap().click();
        h.run_steps(3);
        assert!(h.query_all_by_label(marker).next().is_some(), "{page}: {marker}");
        shot(&mut h, &format!("settings-{}.png", page.to_lowercase().replace(" & ", "-").replace(' ', "-")));
    }
    h.get_by_label("Appearance").click();
    h.run_steps(2);
    h.get_by_label("Light").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Configure(s) if s.look == Look::Light)));
    h.get_by_label("Sessions").click();
    h.run_steps(2);
    h.get_all_by_label("Sign out").last().unwrap().click();
    h.run_steps(2);
    // Nothing happens before the password is given.
    assert!(!sent.borrow().iter().any(|c| matches!(c, Command::Account(account::Action::RemoveDevices { .. }))));
    h.get_by_label("Sign out these sessions?");
}

#[test]
fn room_settings_pages() {
    use tessera::backend::rooms::{Action, LEVELS};
    let mut state = sample();
    state.details = Details { room: "!garden".into(), version: "12".into(), join: "invite".into(), history: "shared".into(), mine: 100, levels: LEVELS.iter().map(|l| (l.0.to_owned(), 50)).collect(), aliases: vec!["#garden:x".into()], knocking: vec![MemberRow { user_id: "@kim:x".into(), name: "Kim".into(), ..MemberRow::default() }], widgets: vec![Widget { id: "w".into(), name: "Planting plan".into(), url: "https://plan.example".into(), kind: "m.custom".into(), wait_for_load: true }], ..Details::default() };
    let (mut h, sent) = open(state, egui::Theme::Light);
    room_settings(&mut h);
    for (page, marker) in [("General", "Leave room"), ("Security & Privacy", "Who can join"), ("Roles & Permissions", "Ban people"), ("Moderation", "Let in"), ("Extensions", "Planting plan"), ("Advanced", "Upgrade")] {
        h.get_all_by_label(page).last().unwrap().click();
        h.run_steps(3);
        assert!(h.query_all_by_label(marker).next().is_some(), "{page}: {marker}");
        shot(&mut h, &format!("room-{}.png", page.to_lowercase().replace(" & ", "-")));
    }
    h.get_by_label("Security & Privacy").click();
    h.run_steps(2);
    h.get_by_label("Anyone can ask to join").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Room { action: Action::SetJoin(rule), .. } if rule == "knock")));
}

#[test]
fn search_and_side_panels() {
    let mut state = sample();
    state.search = Search { query: "basil".into(), results: vec![Found { room: "!garden".into(), event_id: "$old".into(), sender: "@ada:x".into(), time_ms: T, text: "Basil needs sun".into() }], running: false };
    let (mut h, sent) = open(state, egui::Theme::Dark);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    h.run_steps(3);
    h.event(egui::Event::Text("basil".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    shot(&mut h, "search.png");
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Search { query, room: Some(_) } if query == "basil")));
    h.get_all_by_label("Basil needs sun").last().unwrap().click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::OpenAt { event_id, .. } if event_id == "$old")));
    h.get_all_by_label("People 12").next().unwrap().click();
    h.run_steps(3);
    h.get_all_by_label("Ada").last().unwrap();
    shot(&mut h, "people.png");
}

#[test]
fn right_to_left_and_hidden_text() {
    let mut state = sample();
    let rich = |plain: &str, html: Option<&str>| Body::Text { plain: plain.into(), html: html.map(Into::into), emote: false, notice: false };
    state.timeline.rows = [
        rich("שלום עולם, זה מבחן של Tessera בגרסה 2.0 עם https://example.org בפנים", None),
        rich("مرحبا بالعالم، هذا اختبار", None),
        rich("The word שלום means peace, and سلام does too.", None),
        rich("x", Some("<strong>חזק</strong> ואז <em>נטוי</em> ועוד טקסט ארוך מאוד כדי שהשורה תישבר לשתי שורות לפחות בתוך החלון הזה, כי רק כך אפשר לראות את סדר השורות הנכון ולא הפוך")),
        rich("x", Some("Ending: <span data-mx-spoiler>the gardener did it</span>, <span data-mx-color=\"#ff8800\">orange</span>")),
    ].into_iter().enumerate().map(|(i, b)| Row::Message(Box::new(message(i as u64 * 10, "Ada", b)))).collect();
    let (mut h, sent) = open(state, egui::Theme::Dark);
    shot(&mut h, "directions.png");
    assert!(h.query_by_label("the gardener did it").is_none());
    h.get_by_label("Hidden. Click to show.").click();
    h.run_steps(3);
    h.get_by_label("the gardener did it");
    write(&mut h, "שלום עולם, זה one two (מבחן");
    h.event(egui::Event::Text(")".into()));
    h.run_steps(3);
    shot(&mut h, "directions-typed.png");
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Send { text, .. } if text == "שלום עולם, זה one two (מבחן)")));
}

#[test]
fn attachments_and_previews() {
    let mut state = sample();
    let media = |kind, name: &str| Media { kind, source: name.into(), name: name.into(), mime: String::new(), size: 48_000, width: 0, height: 0, duration_ms: 12_000, waveform: (0..60).map(|i| (i as f32 / 5.0).sin().abs()).collect(), thumbnail: None };
    let mut linked = message(4, "Ada", text("Look: https://example.org/beans"));
    linked.link = Some("https://example.org/beans".into());
    state.links.insert("https://example.org/beans".into(), Some(LinkPreview { url: "https://example.org/beans".into(), title: "Growing beans".into(), text: "When to sow and how deep.".into(), site: "Example".into(), image: None }));
    state.settings.link_previews_encrypted = true;
    state.timeline.rows = vec![
        Row::Message(Box::new(message(1, "Ada", Body::Media { media: media(Attachment::Voice, "voice.ogg"), caption: None }))),
        Row::Message(Box::new(message(2, "Jonas", Body::Media { media: media(Attachment::Video, "greenhouse.mp4"), caption: Some("Finally done".into()) }))),
        Row::Message(Box::new(message(3, "Mira", Body::Location { text: "The allotment".into(), geo: "geo:52.2297,21.0122;u=10".into() }))),
        Row::Message(Box::new(linked)),
    ];
    let (mut h, sent) = open(state.clone(), egui::Theme::Dark);
    shot(&mut h, "attachments.png");
    h.get_by_label("Growing beans");
    h.get_all_by_label("Play").next().unwrap().click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Play(m) if m.name == "voice.ogg")));
    // A click on the text opens the menu of the message, on a link that of the link.
    h.get_by_label("The allotment").click_secondary();
    h.run_steps(3);
    shot(&mut h, "message-menu.png");
    h.get_by_label("Forward");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    h.get_all_by_label("https://example.org/beans").next().unwrap().click_secondary();
    h.run_steps(3);
    shot(&mut h, "link-menu.png");
    assert!(h.query_by_label("Forward").is_none(), "the message's menu opened");
    h.get_by_label("Copy link");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    // In encrypted rooms the server only hears of links if the user wants it.
    state.settings.link_previews_encrypted = false;
    state.links.clear();
    let (h, sent) = open(state, egui::Theme::Dark);
    assert!(h.query_by_label("Growing beans").is_none() && !sent.borrow().iter().any(|c| matches!(c, Command::PreviewLink(_))));
}

#[test]
fn registration() {
    let state = State { screen: Screen::SignedOut, sign_up: Some(SignUp::Token), ..State::default() };
    let (mut h, sent) = open(state, egui::Theme::Dark);
    h.get_by_label("Create an account").click();
    h.run_steps(3);
    // The answer for another server isn't used.
    assert!(h.query_by_label("Registration token").is_none());
    h.get_by_label("Continue").click();
    h.run_steps(3);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::LookUp(s) if s == "matrix.org")));
    h.get_by_label("Registration token");
    shot(&mut h, "register.png");
}

#[test]
fn direct_calls_and_spotlight() {
    let mut state = sample();
    state.rooms[1].members = 2;
    state.ringing = Some(Ring { direct: true, room: "!jonas".into(), event_id: "call".into(), caller: "Jonas".into(), video: false });
    let (mut h, sent) = open(state.clone(), egui::Theme::Dark);
    h.get_by_label("Accept").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::AnswerDirectCall)));
    state.ringing = None;
    let caller = |user: &str| Caller { user_id: user.into(), device_id: "D".into(), connected: true, ..Caller::default() };
    state.call = Some(Call { room: "!garden".into(), connected: true, mic: true, encrypted: true, people: vec![caller("@jonas:x"), caller("@ada:x"), caller("@mira:x")], ..Call::default() });
    let (mut h, sent) = open(state, egui::Theme::Dark);
    h.get_by_label("Raise hand or send reaction").click();
    h.run_steps(3);
    shot(&mut h, "reactions.png");
    h.get_by_label("Raise hand").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::RaiseHand(true))));
    h.get_by_label("Adjust view").click();
    h.run_steps(3);
    h.get_by_label("Spotlight").click();
    h.run_steps(3);
    shot(&mut h, "spotlight.png");
}

#[test]
fn long_conversations_only_draw_what_is_in_sight() {
    let mut state = sample();
    state.timeline.rows = (0..3_000).map(|n| Row::Message(Box::new(message(n, if n / 7 % 2 == 0 { "Ada" } else { "Jonas" }, text(&format!("line {n}{}", " and more words".repeat((n % 40) as usize))))))).collect();
    let (mut h, _) = open(state, egui::Theme::Dark);
    h.run_steps(4);
    // The newest one is there, and the oldest isn't.
    assert!(h.query_by_label_contains("line 2999").is_some());
    assert!(h.query_by_label("line 0").is_none());
    let begun = std::time::Instant::now();
    h.run_steps(10);
    let each = begun.elapsed() / 10;
    println!("{each:?} for each picture");
    // Drawing all of them takes about half a second in a test build.
    assert!(each.as_millis() < 120, "{each:?}");
    // Up to the start and back down.
    h.get_by_label_contains("line 2999").hover();
    for _ in 0..3 { h.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, 1.0e6), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }); h.run_steps(20); }
    assert!(h.query_by_label("line 0").is_some() && h.query_by_label_contains("line 2999").is_none());
}

#[test]
fn drafts_stay_with_their_conversation() {
    let state = Rc::new(RefCell::new(sample()));
    let (mut h, sent) = follow(state.clone(), egui::Theme::Dark);
    write(&mut h, "half a thought");
    h.run_steps(2);
    let go = |h: &mut Harness, room: &str, draft: Option<&str>| { { let mut s = state.borrow_mut(); s.timeline.room = room.into(); s.timeline.draft = draft.map(Into::into); } h.run_steps(3); };
    go(&mut h, "!jonas", Some("see [Ada](https://matrix.to/#/@ada:x) there"));
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Draft { room, text } if room == "!garden" && text == "half a thought")));
    // Written before the last restart, with a person in it.
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Send { text, .. } if text == "see [Ada](https://matrix.to/#/@ada:x) there")));
    go(&mut h, "!garden", None);
    // Sent, so the kept one is forgotten.
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Draft { room, text } if room == "!jonas" && text.is_empty())));
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Send { text, .. } if text == "half a thought")));
}

#[test]
fn an_unverified_session_says_so() {
    let mut state = sample();
    let (h, _) = open(state.clone(), egui::Theme::Dark);
    assert!(h.query_by_label("Verify with another session").is_none(), "nothing is said before it is known");
    state.unverified = true;
    let (mut h, sent) = open(state, egui::Theme::Dark);
    shot(&mut h, "unverified.png");
    h.get_by_label("Verify with another session").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Verify(None))));
    h.get_by_label("Later").click();
    h.run_steps(3);
    assert!(h.query_by_label("Verify with another session").is_none());
}

#[test]
fn warnings_about_identities_and_sessions() {
    let mut state = sample();
    state.new_devices = vec![Device { id: "NEWONE".into(), name: "Unknown phone".into(), ..Device::default() }];
    state.changed = vec![Changed { user_id: "@ada:x".into(), name: "Ada".into(), verified: true }];
    let (mut h, sent) = open(state.clone(), egui::Theme::Dark);
    shot(&mut h, "warnings.png");
    write(&mut h, "a secret");
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert!(!sent.borrow().iter().any(|c| matches!(c, Command::Send { .. })), "nothing is sent to someone who may be somebody else");
    h.get_by_label("Go on without verification").click();
    h.get_by_label("Yes, that was me").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::AcceptIdentity(u) if u == "@ada:x")) && sent.borrow().iter().any(|c| matches!(c, Command::AcceptSessions)));

    state.locked = true;
    let (mut h, sent) = open(state.clone(), egui::Theme::Light);
    shot(&mut h, "locked.png");
    h.get_by_label("Continue in browser").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::SignInAgain(p) if p.is_empty())));

    state.locked = false;
    state.history = Some(vec![(T, "first words".into()), (T + 60_000, "better words".into())]);
    let (mut h, _) = open(state, egui::Theme::Dark);
    shot(&mut h, "history.png");
    h.get_by_label("first words");
}

#[test]
fn calls_ask_for_pictures_in_the_size_they_have() {
    let mut state = sample();
    let caller = |user: &str| Caller { user_id: user.into(), device_id: "D".into(), connected: true, ..Caller::default() };
    state.call = Some(Call { room: "!garden".into(), connected: true, mic: true, encrypted: true, screens: vec![("s1".into(), "Left screen".into())], people: vec![Caller { open: true, ..caller("@jonas:x") }, Caller { silenced: true, ..caller("@ada:x") }, caller("@mira:x")], ..Call::default() });
    let (mut h, sent) = open(state.clone(), egui::Theme::Dark);
    shot(&mut h, "call-warning.png");
    let sizes = |sent: &Sent| sent.borrow().iter().filter_map(|c| if let Command::CallView(v) = c { Some(v.clone()) } else { None }).collect::<Vec<_>>();
    let told = sizes(&sent);
    assert!(told.last().is_some_and(|v| v.len() == 3 && v.values().all(|w| *w >= 160 && w % 160 == 0)), "{told:?}");
    h.run_steps(5);
    assert_eq!(sizes(&sent).len(), told.len(), "nothing changed");
    h.get_by_label("Share screen").click();
    h.run_steps(3);
    h.get_by_label("Left screen").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::ShareFrom(s) if s == "s1")));
    // In another conversation only a small window is left of it.
    state.timeline.room = "!jonas".into();
    let (_h, sent) = open(state, egui::Theme::Dark);
    assert!(sizes(&sent).last().is_some_and(|v| v.len() == 1 && v.values().all(|w| *w <= 480)));
}

#[test]
fn shared_screens_can_be_hidden() {
    let mut state = sample();
    let caller = |user: &str| Caller { user_id: user.into(), device_id: "D".into(), connected: true, ..Caller::default() };
    let picture = std::sync::Arc::new(Frame::new(1, 160, 90, vec![200; 160 * 90 * 4]));
    state.call = Some(Call { room: "!garden".into(), connected: true, mic: true, encrypted: true, people: vec![Caller { screen: Some(picture), ..caller("@jonas:x") }, caller("@ada:x")], ..Call::default() });
    let (mut h, sent) = open(state.clone(), egui::Theme::Dark);
    shot(&mut h, "screen-shared.png");
    h.get_by_label("Stop watching this screen").click();
    h.run_steps(2);
    let asked = |sent: &Sent, wanted: bool| sent.borrow().iter().any(|c| matches!(c, Command::HideScreen { user, device, on } if user == "@jonas:x" && device == "D" && *on == wanted));
    assert!(asked(&sent, true));

    let jonas = &mut state.call.as_mut().unwrap().people[0];
    (jonas.screen, jonas.hidden, jonas.reaction) = (None, true, Some("🎉".into()));
    let (mut h, sent) = open(state, egui::Theme::Dark);
    shot(&mut h, "screen-hidden.png");
    assert!(h.query_by_label("Stop watching this screen").is_none());
    h.get_by_label("Watch their screen").click();
    h.run_steps(2);
    assert!(asked(&sent, false));
}

#[test]
fn small_windows_keep_the_name_of_the_room() {
    let (mut h, _) = open(sample(), egui::Theme::Dark);
    h.set_size(egui::vec2(720.0, 480.0));
    h.run_steps(5);
    shot(&mut h, "small.png");
    // It is in the list too, further to the left, and where the conversation begins, further down.
    let name = h.get_all_by_label("Garden plans").map(|n| n.rect()).filter(|r| (0.0..64.0).contains(&r.top())).max_by(|a, b| a.left().total_cmp(&b.left())).unwrap();
    let call = h.get_by_label("Video call").rect();
    assert!(name.width() > 60.0 && name.right() <= call.left(), "{name:?} {call:?}");
    h.get_by_label("Room info").click();
    h.run_steps(3);
    shot(&mut h, "small-info.png");
    h.get_by_label("People 12").click_accesskit();
    h.run_steps(3);
    shot(&mut h, "small-people.png");
    // The list has all the room, and the conversation comes back afterwards.
    assert!(h.query_by_label("Moderator").is_some());
    assert_eq!(h.query_all_by_role(egui::accesskit::Role::MultilineTextInput).count(), 0);
    h.get_by_label("Close").click();
    h.run_steps(3);
    assert_eq!(h.query_all_by_role(egui::accesskit::Role::MultilineTextInput).count(), 1);
}

/// Hills in the evening, so the pictures for the README need no real photo.
fn hills(width: u32, height: u32) -> Frame {
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
    let ridges = [(0.50, 0.050, 5.0, 0.4, [146.0, 108.0, 142.0]), (0.62, 0.045, 7.0, 2.1, [98.0, 84.0, 128.0]), (0.75, 0.050, 4.0, 4.0, [52.0, 72.0, 92.0]), (0.88, 0.035, 9.0, 1.2, [24.0, 48.0, 56.0])];
    let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x as f32 / width as f32, y as f32 / height as f32))).flat_map(|(x, y)| {
        let mut colour = mix([72.0, 82.0, 148.0], [252.0, 186.0, 124.0], y * 1.9);
        let sun = ((x - 0.68) * width as f32 / height as f32).hypot(y - 0.36);
        colour = mix(colour, [255.0, 240.0, 206.0], ((0.085 - sun) * height as f32).clamp(0.0, 1.0).max((0.42 - sun) * 0.9));
        for (base, high, often, shift, of) in ridges {
            let top = base + high * ((x * often + shift).sin() + 0.45 * (x * often * 2.7 + shift * 3.0).sin());
            colour = mix(colour, mix(of, [250.0, 190.0, 150.0], (0.30 - (y - top)) * 0.35), (y - top) * height as f32);
        }
        [colour[0] as u8, colour[1] as u8, colour[2] as u8, 255]
    }).collect();
    Frame::new(1, width, height, pixels)
}

/// A finer picture than the other tests need, without the margin of the test window.
fn portrait(state: State, theme_choice: egui::Theme, press: &[&str]) -> image::RgbaImage {
    let (mut h, _) = window(Rc::new(RefCell::new(state)), theme_choice, 1.5);
    // Fonts for letters and emoji come in over several rounds.
    h.run_steps(20);
    // Of several with that name, the one furthest to the left.
    for label in press { h.get_all_by_label(label).min_by(|a, b| a.rect().left().total_cmp(&b.rect().left())).unwrap().click(); h.run_steps(5); }
    // Nothing stays lit up under the pointer.
    h.event(egui::Event::PointerGone);
    h.run_steps(20);
    let mut whole = h.render().expect("render");
    let edge = 12;
    let (width, height) = (whole.width() - 2 * edge, whole.height() - 2 * edge);
    image::imageops::crop(&mut whole, edge, edge, width, height).to_image()
}

/// Makes the pictures in the README: `cargo test --test screens -- --ignored pictures_for_the_readme`.
/// The people and what they say are made up.
#[test]
#[ignore = "writes to docs"]
fn pictures_for_the_readme() {
    let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    let mut state = sample();
    state.verified = true;
    state.recovery = Recovery::Enabled;
    state.timeline.typing.clear();
    state.rooms[0].members = 4;
    state.members.push(MemberRow { user_id: "@noor:x".into(), name: "Noor".into(), ..MemberRow::default() });
    let photo = Media { kind: Attachment::Image, source: "hills".into(), name: "evening.jpg".into(), mime: "image/jpeg".into(), size: 2_400_000, width: 960, height: 540, duration_ms: 0, waveform: vec![], thumbnail: None };
    state.pictures.insert("hills".into(), Picture::Ready(std::sync::Arc::new(hills(960, 540))));
    state.rooms[0].preview = "Ada: Saturday it is!".into();
    state.rooms.insert(3, RoomRow { id: "!hike".into(), name: "Autumn hike".into(), preview: "Jonas: evening.jpg".into(), time_ms: T, members: 5, encrypted: true, ..RoomRow::default() });
    let mut shown = message(1, "Jonas", Body::Media { media: photo, caption: Some("The view from the allotment last night".into()) });
    shown.reactions = vec![Reaction { key: "😍".into(), count: 4, mine: true, who: vec![] }, Reaction { key: "🌄".into(), count: 2, mine: false, who: vec![] }];
    let mut answer = message(3, "Mira", text("Beautiful! Does Saturday work for planting?"));
    answer.reply = Some(Reply { event_id: "$event1".into(), sender: "Jonas".into(), text: "The view from the allotment last night".into() });
    answer.read_by = vec!["@jonas:x".into(), "@ada:x".into()];
    state.timeline.rows = vec![Row::Day(T), Row::Message(Box::new(shown)), Row::Message(Box::new(answer)), Row::Message(Box::new(message(4, "Ada", text("Saturday it is! I'll bring the beans and the good shovel 🌱"))))];
    portrait(state.clone(), egui::Theme::Dark, &[]).save(docs.join("conversation.png")).unwrap();

    let html = "<p>Plan for <strong>Saturday</strong>:</p><ol><li>Dig the two beds by the fence</li><li>Plant beans and tomatoes</li><li>Water <em>gently</em></li></ol><pre><code class=\"language-rust\">let beans = 40;\nlet rows = beans / 8; // five each</code></pre>";
    let mut plan = message(1, "Ada", Body::Text { plain: "Plan".into(), html: Some(html.into()), emote: false, notice: false });
    plan.reactions = vec![Reaction { key: "👍".into(), count: 5, mine: true, who: vec![] }];
    let mut light = state.clone();
    let poll = sample().timeline.rows.into_iter().find(|r| matches!(r, Row::Message(m) if matches!(m.body, Body::Poll(_)))).unwrap();
    light.timeline.rows = vec![Row::Day(T), Row::Message(Box::new(plan)), poll, Row::Message(Box::new(message(6, "Mira", text("By the fence, they need something to climb"))))];
    let page = portrait(light, egui::Theme::Light, &["People 4"]);
    page.save(docs.join("light.png")).unwrap();

    let mut threads = state.clone();
    threads.fresh_threads = fresh_threads();
    let note = |n: u64, who: &str, change| {
        let mut m = message(n, who, Body::Status(String::new()));
        m.note = Some(Box::new(Note { change, user: m.sender.clone(), name: who.into(), avatar: None }));
        Row::Message(Box::new(m))
    };
    threads.timeline.rows.extend([note(5, "Noor", Change::Joined), note(6, "Lena", Change::Joined), note(7, "Theo", Change::Joined), note(8, "Jonas", Change::Picture)]);
    threads.timeline.rows.push(Row::Message(Box::new(message(9, "Ada", text("Welcome, everyone! We meet at ten by the gate.")))));
    portrait(threads, egui::Theme::Light, &["Threads"]).save(docs.join("threads.png")).unwrap();
    let mut lobby = state.clone();
    lobby.preview = Preview::Seen(std::sync::Arc::new(hills(960, 540)));
    portrait(lobby, egui::Theme::Dark, &["Video call"]).save(docs.join("lobby.png")).unwrap();

    let screen = Frame::new(2, page.width(), page.height(), page.into_raw());
    let caller = |user: &str| Caller { user_id: user.into(), device_id: "D".into(), connected: true, ..Caller::default() };
    state.call = Some(Call { room: "!garden".into(), connected: true, mic: true, encrypted: true, people: vec![
        Caller { speaking: true, screen: Some(std::sync::Arc::new(screen)), ..caller("@ada:x") }, Caller { hand: true, ..caller("@jonas:x") },
        Caller { muted: true, reaction: Some("🎉".into()), ..caller("@noor:x") }, caller("@mira:x"),
    ], ..Call::default() });
    portrait(state, egui::Theme::Dark, &[]).save(docs.join("call.png")).unwrap();
}

#[test]
fn messages_can_look_in_three_ways() {
    let mut state = sample();
    state.settings.view.maths = true;
    let html = |h: &str| Body::Text { plain: "formatted".into(), html: Some(h.into()), emote: false, notice: false };
    let code: String = (1..=30).map(|n| format!("let line{n} = {n};\n")).collect();
    state.timeline.rows.extend([
        message(7, "Mira", html("The area is <span data-mx-maths=\"\\frac{\\pi r^2}{2}\">x</span> each")),
        message(8, "Ada", html(&format!("<pre><code class=\"language-rust\">{code}</code></pre>"))),
        message(9, "Mira", text("🎉🌱")),
    ].map(|m| Row::Message(Box::new(m))));
    for (layout, name) in [(tessera::settings::Layout::Modern, "layout-modern.png"), (tessera::settings::Layout::Bubbles, "layout-bubbles.png"), (tessera::settings::Layout::Irc, "layout-irc.png")] {
        state.settings.view.layout = layout;
        let (mut h, _) = open(state.clone(), if layout == tessera::settings::Layout::Irc { egui::Theme::Light } else { egui::Theme::Dark });
        h.run_steps(6);
        shot(&mut h, name);
        h.get_by_label("Show all lines").click();
        h.run_steps(3);
        h.get_by_label("Show less");
    }
}

#[test]
fn the_new_choices_are_offered() {
    let (mut h, sent) = open(sample(), egui::Theme::Dark);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run_steps(3);
    for (tab, picture) in [("Appearance", "settings-look.png"), ("Preferences", "settings-messages.png"), ("Encryption", "settings-security.png")] {
        h.get_all_by_label(tab).next().unwrap().click();
        h.run_steps(3);
        shot(&mut h, picture);
        if tab == "Appearance" { h.get_by_label("High contrast").click(); h.run_steps(2); }
        if tab == "Preferences" { h.get_by_label("Show polls button").click_accesskit(); h.run_steps(2); }
    }
    let changed: Vec<_> = sent.borrow().iter().filter_map(|c| if let Command::Configure(s) = c { Some(s.clone()) } else { None }).collect();
    assert!(changed.iter().any(|s| s.colours == theme::CONTRAST) && changed.iter().any(|s| !s.writing.polls));
}

#[test]
fn unwanted_senders_and_strangers() {
    let mut state = sample();
    state.common.banned = vec![Banned { what: "@jon*:x".into(), server: false, reason: "spam".into(), list: "!l:x".into() }];
    state.unsure = Some(("!garden".into(), "@nobody:x".into()));
    state.update = Some(("9.9.9".into(), "https://example.org".into()));
    let (mut h, sent) = open(state, egui::Theme::Dark);
    shot(&mut h, "hidden-senders.png");
    assert_eq!(h.query_all_by_label("Show anyway").count(), 2);
    h.query_all_by_label("Show anyway").next().unwrap().click();
    h.run_steps(3);
    assert_eq!(h.query_all_by_label("Show anyway").count(), 1);
    h.get_by_label("Invite anyway").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::InviteAnyway(true))));
}

#[test]
fn pictures_from_packs_go_into_the_text() {
    let mut state = sample();
    state.stickers = vec![Sticker { name: "Cat".into(), code: "cat".into(), source: "mxc://x/cat".into(), pack: "Pets".into(), alone: false, inline: true }];
    let (mut h, sent) = open(state, egui::Theme::Dark);
    h.get_by_label("Emoji").click();
    h.run_steps(3);
    shot(&mut h, "own-emoji.png");
    h.get_by_label("cat").click();
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let sent = sent.borrow();
    let text = sent.iter().find_map(|c| if let Command::Send { text, .. } = c { Some(text.clone()) } else { None }).unwrap();
    assert!(text.contains("<img data-mx-emoticon") && text.contains("src=\"mxc://x/cat\"") && tessera::links::readable(&text) == ":cat:", "{text}");
}

#[test]
fn calls_float_hold_and_have_their_own_rooms() {
    let mut state = sample();
    state.rooms[3].video = true;
    state.timeline.room = "!call".into();
    let (mut h, sent) = open(state.clone(), egui::Theme::Dark);
    shot(&mut h, "video-room.png");
    // At the door one chooses what is on from the start.
    h.get_by_label("Mute microphone").click();
    h.run_steps(2);
    h.get_by_label("Join call").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::StartCall { room, video: true } if room == "!call")) && sent.borrow().iter().any(|c| matches!(c, Command::MuteMicrophone(true))));
    let caller = |user: &str| Caller { user_id: user.into(), device_id: "D".into(), connected: true, open: true, ..Caller::default() };
    state.call = Some(Call { room: "!call".into(), connected: true, mic: true, people: vec![caller("@jonas:x"), caller("@mira:x")], ..Call::default() });
    let (mut h, _) = open(state.clone(), egui::Theme::Dark);
    shot(&mut h, "video-room-joined.png");
    state.timeline.room = "!garden".into();
    let (mut h, sent) = open(state, egui::Theme::Light);
    h.run_steps(4);
    shot(&mut h, "floating-call.png");
    h.get_by_label("Leave call").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::LeaveCall)));
}

#[test]
fn files_polls_and_searches() {
    let mut state = sample();
    let media = Media { kind: Attachment::File, source: "s".into(), name: "plan.pdf".into(), mime: "application/pdf".into(), size: 9_000, width: 0, height: 0, duration_ms: 0, waveform: vec![], thumbnail: None };
    state.timeline.rows.push(Row::Message(Box::new(message(7, "Ada", Body::Media { media: media.clone(), caption: None }))));
    state.settings.searches = vec!["tomatoes".into()];
    state.polls = Some(("!garden".into(), vec![PastPoll { event_id: "$p".into(), question: "Which day?".into(), sender: "Ada".into(), time_ms: T, closed: true }], false));
    let (mut h, sent) = open(state.clone(), egui::Theme::Dark);
    h.get_by_label("Read").click();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    h.run_steps(3);
    h.get_by_label("tomatoes").click();
    h.run_steps(2);
    shot(&mut h, "recent-searches.png");
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Read { page: 0, .. })) && sent.borrow().iter().any(|c| matches!(c, Command::Search { query, .. } if query == "tomatoes")));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Period);
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Period);
    h.run_steps(2);
    h.get_by_label("Polls").click_accesskit();
    h.run_steps(3);
    shot(&mut h, "polls.png");
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Which day?").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::OpenAt { event_id, .. } if event_id == "$p")));
    state.reading = Some(Reading { media, page: 0, pages: 3, picture: Some(std::sync::Arc::new(Frame::new(1, 300, 400, vec![255; 300 * 400 * 4]))), failed: None });
    let (mut h, sent) = open(state, egui::Theme::Dark);
    shot(&mut h, "pdf.png");
    h.get_by_label("Next page").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Read { page: 1, .. })));
}

#[test]
fn doubtful_messages_have_a_small_sign() {
    for (layout, name) in [(tessera::settings::Layout::Modern, "doubt-modern.png"), (tessera::settings::Layout::Bubbles, "doubt-bubbles.png"), (tessera::settings::Layout::Irc, "doubt-irc.png")] {
        let mut state = sample();
        state.settings.view.layout = layout;
        for (n, who, words) in [(7, "Ada", "From my old laptop"), (8, "Ada", "And one more"), (9, "Mira", "Mine from elsewhere")] {
            let mut m = message(n, who, text(words));
            m.warning = Some("This message came from a device that isn't verified".into());
            state.timeline.rows.push(Row::Message(Box::new(m)));
        }
        let (mut h, _) = open(state, egui::Theme::Dark);
        assert!(h.query_by_label("Unverified").is_none());
        assert_eq!(h.get_all_by_label("This message came from a device that isn't verified").count(), 3);
        shot(&mut h, name);
    }
}

#[derive(Debug)]
struct Dropped(std::path::PathBuf);
impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path { &self.0 }
    fn bytes(&self) -> Result<Vec<u8>, String> { std::fs::read(&self.0).map_err(|e| e.to_string()) }
}

#[test]
fn enter_sends_files() {
    let file = std::env::temp_dir().join(format!("tessera-enter-{}.txt", std::process::id()));
    std::fs::write(&file, "hello").unwrap();
    let (mut h, sent) = open(sample(), egui::Theme::Dark);
    // Something is being written, and must stay where it is.
    write(&mut h, "half a thought");
    h.input_mut().dropped_files.push(std::sync::Arc::new(Dropped(file.clone())));
    h.run_steps(3);
    h.get_by_label("Send this file?");
    shot(&mut h, "upload.png");
    h.event(egui::Event::Text("look".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.query_by_label("Send this file?").is_none());
    let files = |sent: &Sent| sent.borrow().iter().filter_map(|c| if let Command::Compose { action: tessera::backend::compose::Action::File { path, caption, .. }, .. } = c { Some((path.clone(), caption.clone())) } else { None }).collect::<Vec<_>>();
    let got = files(&sent);
    assert!(got.len() == 1 && got[0] == (file.clone(), "look".to_owned()), "{got:?}");
    assert!(!sent.borrow().iter().any(|c| matches!(c, Command::Send { .. })));
    // The next Enter sends the words.
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Send { text, .. } if text == "half a thought")));
    let _ = std::fs::remove_file(file);
}

#[test]
fn last_messages_can_be_hidden() {
    let mut state = sample();
    state.settings.last_messages = false;
    let (mut h, sent) = open(state, egui::Theme::Dark);
    shot(&mut h, "no-last-messages.png");
    h.get_by_label("Room Options").click();
    h.run_steps(3);
    h.get_by_label("Show message previews").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Configure(s) if s.last_messages)));
}

#[test]
fn faces_come_from_the_other_person_and_are_tried_again() {
    let mut state = sample();
    state.rooms[1].other = Some("mxc://x/jonas".into());
    let wanted = |sent: &Sent| sent.borrow().iter().any(|c| matches!(c, Command::LoadPicture { source, .. } if source == "mxc://x/jonas"));
    assert!(wanted(&open(state.clone(), egui::Theme::Dark).1));
    state.pictures.insert("mxc://x/jonas".into(), Picture::Failed(now_ms()));
    assert!(!wanted(&open(state.clone(), egui::Theme::Dark).1));
    state.pictures.insert("mxc://x/jonas".into(), Picture::Failed(now_ms() - RETRY_MS - 1));
    assert!(wanted(&open(state, egui::Theme::Dark).1));
}

#[test]
fn enter_sends_no_files_to_a_changed_identity() {
    let mut state = sample();
    state.changed = vec![Changed { user_id: "@ada:x".into(), name: "Ada".into(), verified: true }];
    let open_room = state.timeline.room.clone();
    state.rooms.iter_mut().find(|r| r.id == open_room).unwrap().encrypted = true;
    let (mut h, sent) = open(state, egui::Theme::Dark);
    h.input_mut().dropped_files.push(std::sync::Arc::new(Dropped("/tmp/nothing.txt".into())));
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h.get_by_label("Send this file?");
    assert!(!sent.borrow().iter().any(|c| matches!(c, Command::Compose { .. })));
}

/// The pointer as a hand moves it: over there first, and the button stays down for a few pictures.
fn press(h: &mut Harness, at: egui::Pos2) {
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(3);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: h.ctx.input(|i| i.modifiers) });
        h.run_steps(3);
    }
}

/// Moves over a message, so that its buttons show up.
fn over(h: &mut Harness, words: &str) {
    let at = h.get_by_label_contains(words).rect().center();
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(3);
}

/// Three messages of one person right below each other, where the buttons of one lie over the one before.
fn close_together() -> State {
    let mut state = sample();
    state.timeline.typing.clear();
    state.timeline.rows = (0..3).map(|n| { let mut m = message(n, "Ada", text(["Bring the ladder", "And the long rope", "And some tea"][n as usize])); m.time_ms = T + n; Row::Message(Box::new(m)) }).collect();
    state
}

#[test]
fn the_buttons_of_a_message_can_be_pressed() {
    let (mut h, sent) = open(close_together(), egui::Theme::Dark);
    over(&mut h, "And the long rope");
    // The upper part is over the message before.
    let more = h.get_by_label("More").rect();
    press(&mut h, more.center_top() + egui::vec2(0.0, 3.0));
    shot(&mut h, "message-menu.png");
    let copy = h.get_by_label("Copy text").rect().center();
    h.get_by_label("Pin");
    press(&mut h, copy);
    assert!(h.query_by_label("Copy text").is_none(), "the menu closes");
    over(&mut h, "And the long rope");
    let reply = h.get_by_label("Reply").rect().center();
    press(&mut h, reply);
    h.get_by_label_contains("Ada: And the long rope");
    assert!(!sent.borrow().iter().any(|c| matches!(c, Command::Delete { .. })));
}

#[test]
fn shift_shows_more_buttons_and_deletes_at_once() {
    let mut state = close_together();
    for row in &mut state.timeline.rows { if let Row::Message(m) = row { (m.mine, m.editable) = (true, true); } }
    let (mut h, sent) = open(state, egui::Theme::Dark);
    over(&mut h, "And the long rope");
    assert!(h.query_by_label("Delete at once").is_none());
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    h.run_steps(3);
    shot(&mut h, "message-shift.png");
    for label in ["Forward", "Copy text", "Copy link", "Pin", "Edit", "More"] { h.get_by_label(label); }
    let delete = h.get_by_label("Delete at once").rect().center();
    press(&mut h, delete);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Delete { event_id, thread: false } if event_id == "$event1")), "{:?}", sent.borrow());
    assert!(h.query_by_label("Delete this message?").is_none());
}

#[test]
fn others_messages_are_only_deleted_by_moderators() {
    let mut state = close_together();
    state.members[0].power = 0;
    let (mut h, _) = open(state, egui::Theme::Dark);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    over(&mut h, "And the long rope");
    h.get_by_label("Copy link");
    assert!(h.query_by_label("Delete at once").is_none());
}

#[test]
fn pinned_messages_stand_above_the_conversation() {
    let mut state = sample();
    let pinned: Vec<_> = (1..=4).map(|n| message(n, "Ada", text(&format!("Pinned thing number {n}")))).collect();
    state.rooms[0].pinned = pinned.iter().map(|m| m.event_id.clone().unwrap()).collect();
    state.pinned = pinned.into_iter().map(|m| Row::Message(Box::new(m))).collect();
    let (mut h, sent) = open(state.clone(), egui::Theme::Dark);
    shot(&mut h, "pinned-banner.png");
    for n in [4, 3, 2, 1, 4] {
        h.get_by_label(&format!("Pinned message Ada: Pinned thing number {n}")).click();
        h.run_steps(3);
        assert!(matches!(sent.borrow().iter().rev().find(|c| matches!(c, Command::OpenAt { .. })), Some(Command::OpenAt { event_id, .. }) if *event_id == format!("$event{n}")));
    }
    h.get_by_label("View all").click();
    h.run_steps(3);
    h.get_by_label("Close list");
    shot(&mut h, "pinned-list.png");
    // One alone needs no list, and none no banner.
    state.pinned.truncate(1);
    let (h, _) = open(state.clone(), egui::Theme::Light);
    assert!(h.query_by_label("View all").is_none() && h.query_by_label("Pinned message Ada: Pinned thing number 1").is_some());
    state.rooms[0].pinned.clear();
    let (h, _) = open(state, egui::Theme::Light);
    assert!(h.query_by_label("Pinned message Ada: Pinned thing number 1").is_none());
}

#[test]
fn calls_tell_how_they_went() {
    let mut state = sample();
    state.rooms[0].in_call = vec!["@ada:x".into(), "@jonas:x".into()];
    let past = |outcome, length_ms, missed| PastCall { outcome, length_ms, missed, since_ms: now_ms() - 65_000, ..PastCall::default() };
    let all = [("Ada", false, past(Outcome::Over, 303_000, false)), ("Ada", false, past(Outcome::Unanswered, 0, true)), ("Mira", true, past(Outcome::Unanswered, 0, false)), ("Jonas", false, past(Outcome::Declined("@mira:x".into()), 0, false)), ("Mira", true, past(Outcome::Unknown, 0, false)), ("Ada", true, past(Outcome::Running, 0, false))];
    state.timeline.rows = all.iter().enumerate().map(|(n, (who, video, _))| Row::Message(Box::new(message(n as u64, who, Body::Call { video: *video })))).collect();
    state.calls = all.into_iter().enumerate().map(|(n, c)| (format!("$event{n}"), c.2)).collect();
    let (mut h, sent) = open(state, egui::Theme::Dark);
    shot(&mut h, "past-calls.png");
    for label in ["Voice call • 5m 3s", "Missed voice call", "Video call • No answer", "You declined a call"] { h.get_by_label(label); }
    assert!(h.query_all_by_label_contains("1m ").count() == 1, "how long it goes on");
    // Another one is above the conversation.
    h.get_all_by_label("Join").max_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap().click();
    h.run_steps(3);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::StartCall { room, video: true } if room == "!garden")));
}

#[test]
fn who_is_around_and_who_was_verified() {
    let mut state = sample();
    state.trusted = ["@jonas:x".to_owned()].into();
    state.rooms[1].partner = Some("@jonas:x".into());
    state.presence = [("@jonas:x", Around::Online, "Digging"), ("@ada:x", Around::Away, ""), ("@mira:x", Around::Offline, "")].map(|(who, state, said)| (who.to_owned(), Presence { state, said: said.into(), seen_ms: 0 })).into();
    let (mut h, _) = open(state.clone(), egui::Theme::Dark);
    h.get_by_label("People 12").click();
    h.run_steps(3);
    shot(&mut h, "people-around.png");
    // Next to the name of the message and in the list, not on others.
    let badges = h.query_all_by_label("Verified person").count();
    assert!(badges >= 2, "{badges}");
    state.timeline.room = "!jonas".into();
    state.settings.view.layout = tessera::settings::Layout::Irc;
    let (mut h, _) = open(state, egui::Theme::Light);
    h.get_by_label("Online · Digging");
    shot(&mut h, "header-around.png");
}

#[test]
fn the_search_goes_to_rooms_and_people() {
    let mut state = sample();
    state.people_found = vec![MemberRow { user_id: "@garry:x".into(), name: "Garry".into(), ..MemberRow::default() }];
    let (mut h, sent) = open(state, egui::Theme::Light);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    shot(&mut h, "spotlight-search.png");
    h.event(egui::Event::Text("gar".into()));
    h.run_steps(3);
    shot(&mut h, "spotlight-found.png");
    // Everything works with the keyboard: the room comes first, then the person.
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::StartDirect(id) if id == "@garry:x")), "{:?}", sent.borrow());
    assert!(h.query_by_label("Public rooms").is_none(), "it closes");
}

#[test]
fn a_call_begins_at_its_door_and_has_the_chat_beside_it() {
    let mut state = sample();
    let (mut h, sent) = open(state.clone(), egui::Theme::Light);
    h.get_by_label("Video call").click();
    h.run_steps(3);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Preview(true))));
    shot(&mut h, "lobby.png");
    assert!(!sent.borrow().iter().any(|c| matches!(c, Command::StartCall { .. })));
    assert_eq!(h.query_all_by_role(egui::accesskit::Role::MultilineTextInput).count(), 0);
    h.get_by_label("Close lobby").click();
    h.run_steps(3);
    assert!(h.query_by_label("Join call").is_none());
    // Nobody is filmed after leaving, or with the camera off.
    assert!(matches!(sent.borrow().iter().rfind(|c| matches!(c, Command::Preview(_))), Some(Command::Preview(false))));
    state.preview = Preview::Seen(std::sync::Arc::new(hills(960, 540)));
    let (mut h, sent) = open(state.clone(), egui::Theme::Dark);
    h.get_by_label("Video call").click();
    h.run_steps(3);
    shot(&mut h, "lobby-camera.png");
    h.get_by_label("Stop video").click();
    h.run_steps(3);
    assert!(matches!(sent.borrow().last(), Some(Command::Preview(false))));
    shot(&mut h, "lobby-off.png");
    state.preview = Preview::Failed("no usable camera was found".into());
    let (mut h, _) = open(state.clone(), egui::Theme::Dark);
    h.get_by_label("Video call").click();
    h.run_steps(3);
    shot(&mut h, "lobby-no-camera.png");
    h.get_by_label("Can't show the camera: no usable camera was found");
    state.preview = Preview::Off;
    let caller = |user: &str| Caller { user_id: user.into(), device_id: "D".into(), connected: true, ..Caller::default() };
    state.me.device_id = "D".into();
    state.call = Some(Call { room: "!garden".into(), connected: true, mic: true, encrypted: true, people: vec![caller("@jonas:x"), caller("@mira:x")], ..Call::default() });
    let (mut h, _) = open(state, egui::Theme::Dark);
    shot(&mut h, "call-two.png");
    h.get_by_label("Chat").click();
    h.run_steps(4);
    shot(&mut h, "call-chat.png");
    assert_eq!(h.query_all_by_role(egui::accesskit::Role::MultilineTextInput).count(), 1);
    // Out of the way, it goes on in a small window and the conversation is back.
    h.get_by_label("Minimise call").click();
    h.run_steps(4);
    shot(&mut h, "call-minimised.png");
    h.get_by_label("Leave call");
    h.get_all_by_label("Return to call").next().unwrap();
}

/// Threads in three rooms, of all kinds.
fn fresh_threads() -> Vec<FreshThread> {
    let thread = |room: &str, root: &str, sender: &str, text: &str, count, mentions, mine| FreshThread { room: room.into(), root: root.into(), sender: sender.into(), text: text.into(), time_ms: T, count, mentions, mine };
    vec![
        thread("!jonas", "$shed", "Jonas", "Who still has the key to the shed? I would like to get the ladder out before the weekend, and the hose, and whatever else is in there", 2, 0, true),
        thread("!garden", "$event1", "Jonas", "The view from the allotment last night", 3, 1, true),
        thread("!garden", "$event6", "Mira", "By the fence, they need something to climb", 0, 0, true),
        thread("!garden", "$seeds", "Noor", "Seeds to swap", 1, 0, false),
    ]
}

#[test]
fn threads_of_all_rooms_are_in_one_list() {
    let mut state = sample();
    let (mut h, _) = open(state.clone(), egui::Theme::Light);
    h.get_all_by_label("Threads").next().unwrap().click();
    h.run_steps(3);
    h.get_by_label("You don't have unread threads you've participated in.");
    state.fresh_threads = fresh_threads();
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let (mut h, sent) = open(state.clone(), theme);
        let rail = |h: &Harness<'_, _>| h.get_all_by_label("Threads").min_by(|a, b| a.rect().left().total_cmp(&b.rect().left())).unwrap().click();
        rail(&mut h);
        h.run_steps(3);
        shot(&mut h, if theme == egui::Theme::Light { "threads-light.png" } else { "threads-dark.png" });
        h.get_by_label("Other threads").click();
        h.run_steps(3);
        h.get_by_label("Garden plans, Noor: Seeds to swap");
        h.get_by_label("My threads").click();
        h.run_steps(3);
        // Leads to another room, and there to the thread.
        h.get_by_label_contains("Jonas, Jonas: Who still has the key").click();
        h.run_steps(3);
        let sent = sent.borrow();
        let room = sent.iter().position(|c| matches!(c, Command::OpenRoom(r) if r == "!jonas")).unwrap();
        assert!(sent[room..].iter().any(|c| matches!(c, Command::OpenThread(root) if root == "$shed")));
        assert!(h.query_by_label("Other threads").is_none());
    }
}

#[test]
fn many_small_notes_become_one() {
    let mut state = sample();
    let note = |n: u64, who: &str, change, text: &str| {
        let mut m = message(n, who, Body::Status(text.into()));
        m.note = Some(Box::new(Note { change, user: m.sender.clone(), name: who.into(), avatar: None }));
        Row::Message(Box::new(m))
    };
    state.timeline.rows = vec![
        note(1, "Ada", Change::Joined, "note 1"), note(2, "Jonas", Change::Joined, "note 2"), note(3, "Noor", Change::Joined, "note 3"), note(4, "Mira", Change::Name, "note 4"), note(5, "Mira", Change::Name, "note 5"),
        // The room's own changes stay where they are.
        note(6, "Ada", Change::Setup, "note 6"), note(7, "Ada", Change::Joined, "note 7"),
    ];
    let (mut h, _) = open(state, egui::Theme::Dark);
    assert!(h.query_by_label("note 3").is_none());
    h.get_by_label("Ada and 2 others joined, Mira changed their name 2 times");
    h.get_by_label("note 6");
    h.get_by_label("note 7");
    shot(&mut h, "notes.png");
    h.get_by_label("expand").click();
    h.run_steps(3);
    h.get_by_label("note 3");
    h.get_by_label("collapse");
}

#[test]
fn nothing_open_an_invitation_and_the_spaces() {
    let mut state = sample();
    state.settings.wide_rail = true;
    state.timeline.room.clear();
    let (mut h, _) = open(state.clone(), egui::Theme::Light);
    shot(&mut h, "welcome.png");
    h.get_by_label("Create a Group Chat").click();
    h.run_steps(3);
    shot(&mut h, "new-room.png");
    state.settings.wide_rail = false;
    state.timeline.room = "!garden".into();
    state.rooms[0].membership = Membership::Invited;
    state.rooms[0].inviter = Some("@jonas:x".into());
    let (mut h, sent) = open(state, egui::Theme::Light);
    shot(&mut h, "invitation.png");
    h.get_by_label("Accept").click();
    h.run_steps(2);
    assert!(sent.borrow().iter().any(|c| matches!(c, Command::Join(room) if room == "!garden")));
}

/// Scrolls a little, as a wheel does, and goes on as soon as the next picture is there.
fn wheel(h: &mut Harness, by: f32) {
    h.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, by), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel });
    h.run_steps(1);
}

/// Where each line of a conversation made by [`lines`] stands, as far as it is in sight.
fn stands(h: &Harness) -> std::collections::BTreeMap<String, f32> {
    h.query_all_by_label_contains("line ").filter_map(|n| { let y = n.rect().top(); (150.0..640.0).contains(&y).then(|| (n.accesskit_node().label().or(n.accesskit_node().value()).unwrap_or_default(), y)) }).collect()
}

fn lines(numbers: std::ops::Range<u64>) -> Vec<Row> { numbers.map(|n| Row::Message(Box::new(message(n, if n / 5 % 2 == 0 { "Ada" } else { "Jonas" }, text(&format!("line {n}{}", " and more".repeat((n * 7 % 90) as usize))))))).collect() }

fn short(all: &std::collections::BTreeMap<String, f32>) -> Vec<(&str, f32)> { all.iter().map(|(k, y)| (k.split(" and").next().unwrap(), *y)).collect() }

/// The largest way that something went which was in sight both times.
fn drift(before: &std::collections::BTreeMap<String, f32>, after: &std::collections::BTreeMap<String, f32>) -> f32 {
    let ways: Vec<f32> = before.iter().filter_map(|(k, y)| Some((after.get(k)? - y).abs())).collect();
    assert!(!ways.is_empty(), "none of {:?} is there any more, but {:?}", short(before), short(after));
    ways.into_iter().fold(0.0, f32::max)
}

/// What changes above the messages one reads doesn't move them, whatever it is, and not even while the wheel turns.
#[test]
fn reading_stays_in_place() {
    let mut state = sample();
    state.timeline.rows = lines(1_000..1_060);
    state.timeline.at_start = false;
    let state = Rc::new(RefCell::new(state));
    let (mut h, _) = follow(state.clone(), egui::Theme::Dark);
    h.run_steps(5);
    far_up(&mut h, "line 1059");
    // Older ones come while it is still turning, which used to lead to the oldest of them.
    for turn in 1..=5u64 {
        wheel(&mut h, 60.0);
        let before = stands(&h);
        let rows = lines(1_000 - turn * 40..1_000 - (turn - 1) * 40);
        { let mut s = state.borrow_mut(); s.timeline.rows.splice(0..0, rows); s.timeline.loading = turn % 2 == 0; }
        wheel(&mut h, 60.0);
        let after = stands(&h);
        assert!(drift(&before, &after) < 150.0, "turn {turn}: {:?} became {:?}", short(&before), short(&after));
        h.run_steps(20);
        let resting = stands(&h);
        h.run_steps(5);
        assert!(drift(&resting, &stands(&h)) < 0.5);
        // Up to what is the oldest now.
        for _ in 0..30 { wheel(&mut h, 400.0); }
        h.run_steps(20);
    }
    // The oldest loses its sender's name to the one before it, but the text stays.
    let before = stands(&h);
    { let mut s = state.borrow_mut(); let more = lines(770..800).into_iter().map(|r| if let Row::Message(mut m) = r { m.sender = "@ada:x".into(); m.sender_name = "Ada".into(); Row::Message(m) } else { r }); s.timeline.rows.splice(0..0, more); }
    h.run_steps(5);
    assert!(drift(&before, &stands(&h)) < 0.5, "{:?} became {:?}", short(&before), short(&stands(&h)));
    for _ in 0..30 { wheel(&mut h, 400.0); }
    h.run_steps(20);
    for _ in 0..4 { wheel(&mut h, -400.0); }
    h.run_steps(20);
    // Many notes that become one, the beginning of the room, and an edit that makes something above longer.
    let before = stands(&h);
    { let mut s = state.borrow_mut(); let mut notes: Vec<Row> = vec![Row::Start, Row::Day(T)]; notes.extend((0..9).map(|n| { let mut m = message(n, "Ada", Body::Status(format!("note {n}"))); m.note = Some(Box::new(Note { change: Change::Setup, user: "@ada:x".into(), name: "Ada".into(), avatar: None })); Row::Message(Box::new(m)) })); s.timeline.rows.splice(0..0, notes); s.timeline.at_start = true; s.timeline.loading = false; }
    h.run_steps(1);
    assert!(drift(&before, &stands(&h)) < 0.5, "{:?} became {:?}", short(&before), short(&stands(&h)));
    h.run_steps(5);
    if let Row::Message(m) = &mut state.borrow_mut().timeline.rows[11] { m.body = text(&"longer than before\n".repeat(12)); }
    h.run_steps(5);
    assert!(drift(&before, &stands(&h)) < 0.5, "{:?} became {:?}", short(&before), short(&stands(&h)));
}

/// At the newest message nothing moves either when older ones come, not for a single picture.
#[test]
fn the_newest_message_stays_in_place() {
    let mut state = sample();
    state.timeline.rows = lines(1_000..1_040);
    state.timeline.at_start = false;
    let state = Rc::new(RefCell::new(state));
    let (mut h, _) = follow(state.clone(), egui::Theme::Dark);
    h.run_steps(10);
    let before = stands(&h);
    assert!(before.keys().any(|k| k.starts_with("line 1039")));
    // Also when the oldest that was there loses its sender's name to the one before it.
    for (from, to) in [(962, 1_000), (922, 962), (880, 922)] {
        state.borrow_mut().timeline.rows.splice(0..0, lines(from..to));
        for _ in 0..4 { h.run_steps(1); assert!(drift(&before, &stands(&h)) < 0.5, "{:?} became {:?}", short(&before), short(&stands(&h))); }
    }
    // A new one is there at once and not a picture later.
    state.borrow_mut().timeline.rows.extend(lines(1_040..1_041));
    h.run_steps(1);
    assert!(stands(&h).keys().any(|k| k.starts_with("line 1040")));
}

/// After a gap in the sync only the newest messages are left. What was being read is loaded again.
#[test]
fn reading_goes_on_after_a_gap_in_the_sync() {
    let mut state = sample();
    state.timeline.rows = lines(1_000..1_100);
    state.timeline.at_start = false;
    let state = Rc::new(RefCell::new(state));
    let (mut h, sent) = follow(state.clone(), egui::Theme::Dark);
    h.run_steps(5);
    far_up(&mut h, "line 1099");
    for _ in 0..3 { wheel(&mut h, -300.0); }
    h.run_steps(20);
    let before = stands(&h);
    let mut from = 1_095;
    let asked = |sent: &Sent| sent.borrow().iter().filter(|c| matches!(c, Command::LoadOlder { thread: false })).count();
    let base = asked(&sent);
    // They come back under other keys.
    let rekeyed = |range| lines(range).into_iter().map(|r| if let Row::Message(mut m) = r { m.key = format!("new {}", m.key); Row::Message(m) } else { r }).collect::<Vec<_>>();
    state.borrow_mut().timeline.rows = rekeyed(from..1_105);
    for n in 1..=3 {
        h.run_steps(4);
        assert_eq!(asked(&sent), base + n, "asked once for each part");
        from -= 40;
        state.borrow_mut().timeline.rows = rekeyed(from.max(1_000)..1_105);
        if from <= 1_000 { break; }
    }
    h.run_steps(4);
    assert!(drift(&before, &stands(&h)) < 1.0, "{:?} became {:?}", short(&before), short(&stands(&h)));
    let count = asked(&sent);
    h.run_steps(20);
    assert_eq!(asked(&sent), count);
    assert!(drift(&before, &stands(&h)) < 1.0);
}

/// Older messages come when they are asked for, or by themselves for those who want that.
#[test]
fn older_messages_wait_for_a_click() {
    for by_itself in [false, true] {
        let mut state = sample();
        state.timeline.rows = lines(1_000..1_060);
        state.timeline.at_start = false;
        state.settings.view.older_by_itself = by_itself;
        let (mut h, sent) = open(state, egui::Theme::Dark);
        h.run_steps(5);
        far_up(&mut h, "line 1059");
        let asked = |sent: &Sent| sent.borrow().iter().filter(|c| matches!(c, Command::LoadOlder { thread: false })).count();
        assert_eq!(asked(&sent), usize::from(by_itself));
        h.get_by_label("Load older messages").click();
        h.run_steps(3);
        assert_eq!(asked(&sent), 1 + usize::from(by_itself));
    }
    // What doesn't fill the window is too little in any case.
    let mut state = sample();
    state.timeline.rows = lines(1_000..1_002);
    state.timeline.at_start = false;
    let (mut h, sent) = open(state, egui::Theme::Dark);
    h.run_steps(5);
    assert_eq!(sent.borrow().iter().filter(|c| matches!(c, Command::LoadOlder { thread: false })).count(), 1);
}

/// The sync begins anew now and then. That takes a second and is nobody's business.
#[test]
fn short_interruptions_move_nothing() {
    let state = Rc::new(RefCell::new(sample()));
    state.borrow_mut().timeline.typing.clear();
    let (mut h, _) = follow(state.clone(), egui::Theme::Dark);
    h.run_steps(5);
    let place = |h: &Harness| h.get_by_label_contains("Saturday work for planting").rect();
    let (before, box_before) = (place(&h), h.get_all_by_role(egui::accesskit::Role::MultilineTextInput).next().unwrap().rect());
    for connection in [Connection::Offline, Connection::Connecting, Connection::Offline] {
        state.borrow_mut().connection = connection;
        h.run_steps(8);
        assert_eq!(place(&h), before);
    }
    state.borrow_mut().connection = Connection::Online;
    h.run_steps(5);
    // Nor does someone who begins to type.
    state.borrow_mut().timeline.typing = vec!["Jonas".into()];
    h.run_steps(5);
    h.get_by_label("Jonas is typing…");
    assert_eq!((place(&h), h.get_all_by_role(egui::accesskit::Role::MultilineTextInput).next().unwrap().rect()), (before, box_before));
    // What lasts is told.
    state.borrow_mut().connection = Connection::Offline;
    h.run_steps(5);
    assert!(h.query_by_label_contains("You're offline").is_none());
    h.run_steps(50);
    h.get_by_label_contains("You're offline");
    state.borrow_mut().connection = Connection::Online;
    h.run_steps(3);
    assert!(h.query_by_label_contains("You're offline").is_none());
}

#[test]
fn files_show_how_far_they_are() {
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let mut state = sample();
        let one = Upload { id: 1, room: "!garden".into(), name: "beds from above.mp4".into(), size: 48_000_000, sent: 21_000_000, total: 50_000_000, ..Upload::default() };
        state.uploads = vec![
            one.clone(), Upload { id: 2, name: "plan.pdf".into(), size: 900_000, sent: 0, total: 0, ..one.clone() },
            Upload { id: 3, name: "harvest.zip".into(), error: Some("upload failed: the file is larger than this server allows".into()), ..one.clone() },
            Upload { id: 4, room: "!jonas".into(), name: "elsewhere.txt".into(), ..one.clone() }, Upload { id: 5, thread: Some("$event1".into()), name: "in a thread.txt".into(), ..one },
        ];
        let state = Rc::new(RefCell::new(state));
        let (mut h, sent) = follow(state.clone(), theme);
        h.run_steps(5);
        shot(&mut h, if theme == egui::Theme::Dark { "uploads.png" } else { "uploads-light.png" });
        h.get_by_label("Uploading beds from above.mp4: 42%");
        h.get_by_label_contains("42%, 20.2 MB of 48.0 MB");
        h.get_by_label_contains("Preparing…");
        h.get_by_label_contains("larger than this server allows");
        assert!(h.query_by_label_contains("elsewhere.txt").is_none() && h.query_by_label_contains("in a thread.txt").is_none());
        h.get_all_by_label("Cancel").next().unwrap().click();
        h.run_steps(2);
        h.get_by_label("Try again").click();
        h.run_steps(2);
        h.get_by_label("Discard").click();
        h.run_steps(2);
        let sent = sent.borrow();
        let has = |f: &dyn Fn(&Command) -> bool| sent.iter().any(f);
        assert!(has(&|c| matches!(c, Command::StopUpload(1))) && has(&|c| matches!(c, Command::RetryUpload(3))) && has(&|c| matches!(c, Command::StopUpload(3))), "{sent:?}");
    }
}
