//! Commands typed into the message box, starting with a slash.
use crate::{backend::{Command, account, compose, rooms}, i18n::t, model::State};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page { Help, Tools, Person(String), Widgets, /** Asks for a picture, and then does this with it. */ Picture(Face) }

/// Whose picture is changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face { Mine, MineHere, Room }

#[derive(Debug)]
pub enum Slash { Do(Vec<Command>), Show(Page), Wrong(String) }

/// Name, what it takes, and what it does.
pub const COMMANDS: [(&str, &str, &str); 51] = [
    ("me", "<text>", "Describes what you're doing"), ("plain", "<text>", "Sends the text without formatting"), ("html", "<html>", "Sends the text as HTML"),
    ("spoiler", "<text>", "Hides the text until it's clicked"), ("shrug", "[text]", "Adds ¯\\_(ツ)_/¯"), ("tableflip", "[text]", "Adds (╯°□°)╯︵ ┻━┻"),
    ("unflip", "[text]", "Adds ┬──┬ ノ( ゜-゜ノ)"), ("lenny", "[text]", "Adds ( ͡° ͜ʖ ͡°)"), ("rainbow", "<text>", "Sends the text in rainbow colours"), ("rainbowme", "<text>", "Describes what you're doing in rainbow colours"),
    ("confetti", "[text]", "Sends the text with confetti"), ("fireworks", "[text]", "Sends the text with fireworks"), ("snowfall", "[text]", "Sends the text with snowfall"), ("hearts", "[text]", "Sends the text with hearts"),
    ("rainfall", "[text]", "Sends the text with rain"), ("spaceinvaders", "[text]", "Sends the text with space invaders"),
    ("nick", "<name>", "Changes your name everywhere"), ("myroomnick", "<name>", "Changes your name in this room"), ("status", "[text]", "Sets your status"), ("myavatar", "[mxc address]", "Changes your picture everywhere"), ("myroomavatar", "[mxc address]", "Changes your picture in this room"), ("roomavatar", "[mxc address]", "Changes the picture of this room"),
    ("goto", "<address>", "Opens a room"),
    ("topic", "<text>", "Changes the topic"), ("roomname", "<name>", "Renames this room"), ("invite", "<user>", "Invites someone"), ("join", "<address>", "Joins a room"),
    ("part", "", "Leaves this room"), ("remove", "<user> [reason]", "Removes someone from this room"), ("kick", "<user> [reason]", "Removes someone from this room"), ("ban", "<user> [reason]", "Bans someone from this room"), ("unban", "<user>", "Lifts a ban"),
    ("op", "<user> [level]", "Changes someone's role"), ("deop", "<user>", "Takes away someone's role"), ("ignore", "<user>", "Hides everything someone writes"), ("unignore", "<user>", "Stops ignoring someone"),
    ("whois", "<user>", "Shows information about someone"), ("verify", "<user>", "Verifies someone"), ("query", "<user>", "Opens a chat with someone"), ("msg", "<user>", "Opens a chat with someone"),
    ("converttodm", "", "Marks this room as a direct chat"), ("converttoroom", "", "Marks this direct chat as a room"), ("jumptodate", "<YYYY-MM-DD>", "Goes to a day in this room"), ("upgraderoom", "<version>", "Moves this room to a newer version"),
    ("holdcall", "", "Puts the direct call on hold"), ("unholdcall", "", "Goes on with the direct call"),
    ("discardsession", "", "Uses new keys for the next messages"), ("addwidget", "<url>", "Adds a widget to this room"), ("widgets", "", "Shows the widgets of this room"), ("devtools", "", "Opens the developer tools"), ("help", "", "Lists all commands"),
];

/// `None` if the text isn't a command. Two slashes send one of them as text.
pub fn parse(text: &str, state: &State, reply_to: Option<&str>, thread: bool) -> Option<Slash> {
    let line = text.strip_prefix('/')?;
    let send = |plain: String, html: Option<String>, emote: bool| Slash::Do(vec![Command::Compose { action: compose::Action::Formatted { plain, html, emote }, reply_to: reply_to.map(Into::into), thread }]);
    if line.starts_with('/') { return Some(Slash::Do(vec![Command::Send { text: line.into(), reply_to: reply_to.map(Into::into), thread }])); }
    let (name, rest) = line.split_once(char::is_whitespace).map_or((line, ""), |(n, r)| (n, r.trim()));
    let name = name.to_lowercase();
    // Paths and dates are more likely meant as text.
    if name.is_empty() || !name.chars().all(char::is_alphanumeric) { return None; }
    let Some((_, takes, _)) = COMMANDS.iter().find(|c| c.0 == name) else { return Some(Slash::Wrong(t("There's no such command. Type // to send a message that starts with a slash.").into())) };
    if takes.starts_with('<') && rest.is_empty() { return Some(Slash::Wrong(format!("/{name} {takes}"))); }
    let room = state.timeline.room.clone();
    let (first, reason) = rest.split_once(char::is_whitespace).map_or((rest, ""), |(a, b)| (a, b.trim()));
    let first = first.trim_end_matches([',', ':']).to_owned();
    // Someone picked from the list arrives as a link.
    let user = || crate::backend::mentioned(rest).unwrap_or_else(|| first.clone());
    let reason = || if rest.starts_with('[') { rest.split_once(')').map_or("", |r| r.1.trim_start_matches(':').trim()) } else { reason }.to_owned();
    let act = |action: rooms::Action| Slash::Do(vec![Command::Room { room: room.clone(), action }]);
    let with = |face: &str| send(if rest.is_empty() { face.to_owned() } else { format!("{rest} {face}") }, None, false);
    if matches!(name.as_str(), "remove" | "kick" | "ban" | "unban" | "op" | "deop" | "ignore" | "unignore" | "whois" | "verify" | "query" | "msg" | "invite") && !(user().starts_with('@') && user().contains(':')) {
        return Some(Slash::Wrong(t("People have addresses like @name:server.").into()));
    }
    Some(match name.as_str() {
        "me" => send(rest.into(), None, true),
        "plain" => send(rest.into(), None, false),
        "html" => send(rest.into(), Some(rest.into()), false),
        "spoiler" => send(t("[Spoiler]").into(), Some(format!("<span data-mx-spoiler>{}</span>", escape(rest))), false),
        "shrug" => with("¯\\_(ツ)_/¯"), "tableflip" => with("(╯°□°)╯︵ ┻━┻"), "unflip" => with("┬──┬ ノ( ゜-゜ノ)"), "lenny" => with("( ͡° ͜ʖ ͡°)"),
        "rainbow" => send(rest.into(), Some(rainbow(rest)), false),
        "rainbowme" => send(rest.into(), Some(rainbow(rest)), true),
        "confetti" => with("🎉"), "fireworks" => with("🎆"), "snowfall" => with("❄"), "hearts" => with("💝"), "rainfall" => with("🌧"), "spaceinvaders" => with("👾"),
        "nick" => Slash::Do(vec![Command::SetDisplayName(rest.into())]),
        "myroomnick" => act(rooms::Action::RoomNick(rest.into())),
        "status" => Slash::Do(vec![Command::Account(account::Action::Status(rest.into()))]),
        "myavatar" | "myroomavatar" | "roomavatar" => {
            let face = match name.as_str() { "myavatar" => Face::Mine, "myroomavatar" => Face::MineHere, _ => Face::Room };
            if rest.is_empty() { Slash::Show(Page::Picture(face)) }
            else if !rest.starts_with("mxc://") { Slash::Wrong(format!("/{name} {takes}")) }
            else { act(rooms::Action::Face { whose: face, source: rest.into() }) }
        }
        "goto" => match state.rooms.iter().find(|r| r.id == first || r.name.eq_ignore_ascii_case(rest)) { Some(r) => Slash::Do(vec![Command::OpenRoom(r.id.clone())]), None if first.starts_with(['#', '!']) => Slash::Do(vec![Command::Join(first)]), None => Slash::Wrong(t("There is no such room.").into()) },
        "topic" => Slash::Do(vec![Command::SetRoomTopic { room, topic: rest.into() }]),
        "roomname" => Slash::Do(vec![Command::SetRoomName { room, name: rest.into() }]),
        "invite" => Slash::Do(vec![Command::Invite { room, user: user() }]),
        "join" => Slash::Do(vec![Command::Join(first)]),
        "part" => Slash::Do(vec![Command::Leave(room)]),
        "remove" | "kick" => Slash::Do(vec![Command::Kick { room, user: user(), reason: reason() }]),
        "ban" => Slash::Do(vec![Command::Ban { room, user: user(), reason: reason() }]),
        "unban" => act(rooms::Action::Unban(user())),
        "op" => { let level = reason(); match if level.is_empty() { Ok(50) } else { level.parse() } { Ok(value) => act(rooms::Action::UserLevel { user: user(), value }), Err(_) => Slash::Wrong(format!("/op {takes}")) } }
        "deop" => act(rooms::Action::UserLevel { user: user(), value: 0 }),
        "ignore" | "unignore" => Slash::Do(vec![Command::Account(account::Action::Ignore { user: user(), on: name == "ignore" })]),
        "whois" => Slash::Show(Page::Person(user())),
        "verify" => Slash::Do(vec![Command::Verify(Some(user()))]),
        "query" | "msg" => Slash::Do(vec![Command::StartDirect(user())]),
        "converttodm" => act(rooms::Action::SetDirect(true)),
        "converttoroom" => act(rooms::Action::SetDirect(false)),
        "jumptodate" => match date(&first) { Some(ms) => Slash::Do(vec![Command::OpenDate { room, ms }]), None => Slash::Wrong(format!("/jumptodate {takes}")) },
        "upgraderoom" => act(rooms::Action::Upgrade(first)),
        "discardsession" => act(rooms::Action::NewKeys),
        "addwidget" => act(rooms::Action::AddWidget { name: t("Custom widget").into(), url: first }),
        "widgets" => Slash::Show(Page::Widgets),
        "holdcall" | "unholdcall" => if state.call.as_ref().is_some_and(|c| c.direct) { Slash::Do(vec![Command::HoldCall(name == "holdcall")]) } else { Slash::Wrong(t("There is no direct call.").into()) },
        "devtools" => Slash::Show(Page::Tools),
        _ => Slash::Show(Page::Help),
    })
}

/// The first moment of a day in local time.
pub fn date(text: &str) -> Option<u64> {
    let day = chrono::NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").ok()?;
    day.and_hms_opt(0, 0, 0)?.and_local_timezone(chrono::Local).earliest()?.timestamp_millis().try_into().ok()
}

fn escape(text: &str) -> String { text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }

fn rainbow(text: &str) -> String {
    let count = text.chars().count().max(1) as f32;
    text.chars().enumerate().map(|(i, c)| {
        if c.is_whitespace() { return c.to_string(); }
        let turn = |shift: f32| (((i as f32 / count + shift) * std::f32::consts::TAU).cos() * 95.0 + 150.0) as u8;
        format!("<font color=\"#{:02x}{:02x}{:02x}\">{}</font>", turn(0.0), turn(-1.0 / 3.0), turn(-2.0 / 3.0), escape(&c.to_string()))
    }).collect()
}

/// The keys that do something, in groups with names.
pub fn keys() -> [(&'static str, Vec<(&'static str, &'static str)>); 5] {
    [
        (t("Room List"), vec![("Ctrl + K", t("Jump to room search")), ("Alt + ↑", t("Previous conversation")), ("Alt + ↓", t("Next conversation")), ("Alt + Shift + ↑", t("Previous unread conversation")), ("Alt + Shift + ↓", t("Next unread conversation"))]),
        (t("Room"), vec![("Ctrl + F", t("Search messages")), ("Ctrl + Shift + U", t("Upload a file")), ("Shift + Esc", t("Mark everything as read")), ("Shift", t("More buttons on the message under the pointer. Deletes without asking."))]),
        (t("Navigation"), vec![("Ctrl + ,", t("Open user settings")), ("Ctrl + .", t("Toggle right panel")), ("Ctrl + Alt + H", t("Go to Home View")), ("Ctrl + /", t("Toggle this dialog")), ("Ctrl + Q", t("Quit"))]),
        (t("Composer"), vec![("↑", t("Edit your last message")), ("Shift + Enter", t("New line"))]),
        (t("Calls"), vec![("Ctrl + D", t("Toggle microphone mute")), ("Ctrl + E", t("Toggle webcam on/off")), ("Space", t("Speak while it is held"))]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> Option<Slash> { let mut state = State { call: Some(crate::model::Call { direct: true, ..Default::default() }), ..State::default() }; state.timeline.room = "!r:x".into(); parse(text, &state, None, false) }

    #[test]
    fn commands_are_understood() {
        assert!(run("hello").is_none() && run("/usr/bin/env").is_none() && run("/ hi").is_none());
        assert!(matches!(run("//me hi"), Some(Slash::Do(c)) if matches!(&c[..], [Command::Send { text, .. }] if text == "/me hi")));
        assert!(matches!(run("/kick @a:x being rude"), Some(Slash::Do(c)) if matches!(&c[..], [Command::Kick { user, reason, .. }] if user == "@a:x" && reason == "being rude")));
        assert!(matches!(run("/ban [Ada B](https://matrix.to/#/@a:x) spam"), Some(Slash::Do(c)) if matches!(&c[..], [Command::Ban { user, reason, .. }] if user == "@a:x" && reason == "spam")));
        assert!(matches!(run("/op @a:x"), Some(Slash::Do(c)) if matches!(&c[..], [Command::Room { action: rooms::Action::UserLevel { value: 50, .. }, .. }])));
        assert!(matches!(run("/ban nobody"), Some(Slash::Wrong(_))) && matches!(run("/nosuch"), Some(Slash::Wrong(_))) && matches!(run("/topic"), Some(Slash::Wrong(_))));
    }

    #[test]
    fn every_command_does_something() {
        for (name, takes, _) in COMMANDS {
            let rest = match name { "jumptodate" => "2026-01-02", _ if takes.contains("user") => "@a:x", _ if takes.contains("mxc") => "mxc://x/y", "goto" => "#a:x", _ => "word" };
            assert!(!matches!(run(&format!("/{name} {rest}")), Some(Slash::Wrong(_)) | None), "{name}");
            assert!(name == "help" || !matches!(run(&format!("/{name} {rest}")), Some(Slash::Show(Page::Help))), "{name} isn't handled");
        }
    }

    #[test]
    fn typed_text_cannot_become_markup() {
        let Some(Slash::Do(c)) = run("/spoiler <img src=x>") else { panic!() };
        assert!(matches!(&c[..], [Command::Compose { action: compose::Action::Formatted { html: Some(h), .. }, .. }] if h.contains("&lt;img")));
        assert!(!rainbow("<b>").contains("<b>"));
    }
}
