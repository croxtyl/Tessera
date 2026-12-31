//! Questions and small forms in front of everything else.
use super::*;
use crate::{backend::{account, compose, rooms::{self, Action, Format}}, slash};
use std::path::PathBuf;

#[derive(Default)]
pub(super) enum Dialog {
    #[default] None,
    NewRoom { name: String, topic: String, encrypted: bool, public: bool, space: bool, video: bool },
    Direct(String), Join(String),
    Invite { room: String, who: String },
    /** Finds conversations and people. */ Spotlight { text: String, /** The row that Enter opens. */ at: usize },
    Settings, Room, Help, Directory { query: String, server: String }, Space(String), Date(String), Leave(String),
    Delete { event_id: String, thread: bool },
    Person(String), Role { user: String, value: i64, own: bool }, Kick { user: String, reason: String, ban: bool }, Sweep(String),
    Forward { event_id: String, search: String, /** The rooms that have it already. */ sent: Vec<String> }, Quit, Report { event_id: Option<String>, reason: String }, Picture(Media),
    Upload { paths: Vec<PathBuf>, caption: String, thread: bool, /** Just opened. */ new: bool },
    Poll { question: String, answers: Vec<String>, many: bool, secret: bool, thread: bool },
    Place { at: String, label: String, thread: bool }, Stickers { thread: bool },
    /// A new section if there is no tag yet.
    Section { tag: Option<String>, name: String, room: Option<String> },
    Profiles { known: Vec<String>, current: String, name: String },
    Export { format: Format, media: bool }, Tools { kind: String, key: String, content: String, state: bool },
}

impl Dialog {
    pub fn spotlight() -> Self { Self::Spotlight { text: String::new(), at: 0 } }

    pub fn tools() -> Self { Self::Tools { kind: String::new(), key: String::new(), content: "{}".into(), state: false } }

    pub fn upload(paths: Vec<PathBuf>, thread: bool) -> Self { Self::Upload { paths, caption: String::new(), thread, new: true } }

    fn width(&self) -> f32 { match self { Self::Settings | Self::Room => 920.0, Self::Picture(_) => 900.0, Self::Spotlight { .. } => 640.0, Self::Tools { .. } | Self::Help => 560.0, _ => 440.0 } }
}

/// People whose name or address matches; returns the one that was picked.
fn people(ui: &mut Ui, typed: &mut String, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) -> Option<String> {
    let field = entry(ui, t("Name or address like @name:server"), typed);
    if ui.memory(|m| m.focused().is_none()) { field.request_focus(); }
    if field.changed() && typed.trim().chars().count() > 1 { out.push(Command::FindPeople(typed.trim().into())); }
    let mut picked = None;
    if typed.trim().chars().count() > 1 { ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show(ui, |ui| for m in &state.people_found {
        let row = ui.horizontal(|ui| {
            avatar(ui, &m.user_id, &m.name, m.avatar.as_deref(), 28.0, pics);
            ui.add(egui::Label::new(bidi::line(&m.name)).truncate());
            ui.add(egui::Label::new(RichText::new(&m.user_id).small().color(palette(ui.ctx()).muted)).truncate());
        }).response.interact(Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &m.name));
        if row.clicked() { picked = Some(m.user_id.clone()); }
    }); }
    picked
}

fn address(text: &str) -> bool { let text = text.trim(); text.starts_with('@') && text.contains(':') }

impl Interface {
    pub(super) fn open_room_settings(&mut self, state: &State, tab: room::Tab, out: &mut Vec<Command>) {
        if let Some(room) = state.rooms.iter().find(|r| r.id == state.timeline.room) { self.room_settings(room, state, tab, out); }
    }

    /// The server ended the session but lets it go on after another sign-in, with all of its keys.
    fn sign_in_again(&mut self, ui: &mut Ui, state: &State, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        modal(ui, "locked").show(ui.ctx(), |ui| {
            ui.set_width(400.0);
            ui.heading(t("Sign in again"));
            ui.label(t("Your server wants to be sure that it's still you. Your messages and keys are kept."));
            ui.label(RichText::new(&state.me.user_id).color(p.muted));
            secret(ui, t("Your password"), &mut self.again);
            if let Some(error) = &state.error { ui.colored_label(p.alert, i18n::said(error)); }
            ui.horizontal(|ui| {
                if ui.add_enabled_ui(!state.busy && !self.again.is_empty(), |ui| primary(ui, if state.busy { t("Signing in…") } else { t("Sign in") }, 120.0)).inner { out.push(Command::SignInAgain(std::mem::take(&mut self.again))); }
                if ui.add_enabled(!state.busy, egui::Button::new(t("Continue in browser"))).clicked() { out.push(Command::SignInAgain(String::new())); }
                if state.busy { if ui.button(t("Cancel")).clicked() { out.push(Command::CancelSignIn); } }
                else if ui.button(RichText::new(t("Sign out")).color(p.alert)).clicked() { out.push(Command::SignOut); }
            });
        });
    }

    pub(super) fn dialogs(&mut self, ui: &mut Ui, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        if state.locked { return self.sign_in_again(ui, state, out); }
        if verification(ui, state, out) { return; }
        if let Some(versions) = &state.history { return history(ui, versions, out); }
        call::ringing(ui, state, pics, out);
        if let Some(ask) = &state.widget_ask { return widget_ask(ui, ask, out); }
        if let Some((title, text)) = &state.raw { return raw(ui, title, text, out); }
        if let Some(open) = &state.reading { return reading(ui, open, pics, out); }
        if matches!(self.dialog, Dialog::None) { return; }
        let p = palette(ui.ctx());
        let mut dialog = std::mem::take(&mut self.dialog);
        let (mut done, room) = (false, state.timeline.room.clone());
        let width = dialog.width().min(ui.ctx().content_rect().width() - 60.0);
        let modal = modal(ui, "dialog").show(ui.ctx(), |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 10.0;
            let mut closer = true;
            let corner = egui::pos2(ui.max_rect().right() - 32.0, ui.max_rect().top());
            match &mut dialog {
                Dialog::None => {}
                Dialog::Settings => { closer = false; self.preferences(ui, state, pics, &mut done, out); }
                Dialog::Room => { closer = false; self.room_page(ui, state, pics, &mut done, out); }
                Dialog::Direct(user) => {
                    ui.heading(t("New direct message"));
                    let picked = people(ui, user, state, pics, out);
                    let go = ui.add_enabled_ui(address(user), |ui| primary(ui, t("Start chat"), 120.0)).inner.then(|| user.trim().to_owned());
                    if let Some(user) = picked.or(go) { out.push(Command::StartDirect(user)); done = true; }
                }
                Dialog::Invite { room, who } => {
                    ui.heading(t("Invite someone"));
                    let picked = people(ui, who, state, pics, out);
                    let go = ui.add_enabled_ui(address(who), |ui| primary(ui, t("Invite"), 120.0)).inner.then(|| who.trim().to_owned());
                    if let Some(user) = picked.or(go) { out.push(Command::Invite { room: room.clone(), user }); who.clear(); done = true; }
                    if ui.button(t("Copy link")).clicked() { out.push(Command::Room { room: room.clone(), action: Action::CopyLink }); }
                }
                Dialog::Join(address) => {
                    ui.heading(t("Join a room"));
                    entry(ui, t("Address like #room:server"), address);
                    let id = address.trim().to_owned();
                    let id = match links::target(&id) { Some(links::Target::Room(r) | links::Target::Message { room: r, .. }) => r, _ => id };
                    let ready = id.starts_with(['#', '!']) && id.len() > 1;
                    ui.horizontal(|ui| {
                        if ui.add_enabled_ui(ready, |ui| primary(ui, t("Join"), 120.0)).inner { out.push(Command::Join(id.clone())); done = true; }
                        if ui.add_enabled(ready, egui::Button::new(t("Ask to join"))).on_hover_text(t("For rooms where someone has to let you in.")).clicked() { out.push(Command::Knock { room: id.clone(), reason: String::new() }); done = true; }
                    });
                }
                Dialog::NewRoom { name, topic, encrypted, public, space, video } => {
                    ui.heading(if *space { t("New space") } else { t("New room") });
                    entry(ui, t("Name"), name);
                    entry(ui, t("What's it about? (optional)"), topic);
                    if !*space { switch(ui, encrypted, t("End-to-end encrypted (can't be turned off later)"), ""); }
                    if !*space { switch(ui, video, t("Video room, all about its call"), ""); }
                    switch(ui, public, t("Anyone can find and join"), "");
                    if ui.add_enabled_ui(!name.trim().is_empty(), |ui| primary(ui, t("Create"), 120.0)).inner {
                        out.push(Command::CreateRoom { name: name.trim().into(), topic: topic.trim().into(), encrypted: *encrypted, public: *public, space: *space, video: *video });
                        done = true;
                    }
                }
                Dialog::Directory { query, server } => {
                    ui.heading(t("Public rooms"));
                    entry(ui, t("Search by name or topic"), query);
                    entry(ui, t("On another server (optional)"), server);
                    if primary(ui, t("Search"), 120.0) { out.push(Command::Browse { query: query.trim().into(), server: server.trim().into() }); }
                    let mut settings = state.settings.clone();
                    if switch(ui, &mut settings.nsfw, t("Also show rooms that are only for adults"), "").changed() { out.push(Command::Configure(settings)); out.push(Command::Browse { query: query.trim().into(), server: server.trim().into() }); }
                    if listed(ui, &state.directory, out) { done = true; }
                }
                Dialog::Space(id) => {
                    ui.heading(t("Rooms in this space"));
                    if listed(ui, &state.space_rooms, out) { done = true; }
                    ui.menu_button(t("Add a room"), |ui| ScrollArea::vertical().max_height(260.0).show(ui, |ui| for r in state.rooms.iter().filter(|r| r.membership == Membership::Joined && r.id != *id && !state.space_children.get(id).is_some_and(|c| c.contains(&r.id))) {
                        if ui.button(&r.name).clicked() { out.push(Command::Room { room: r.id.clone(), action: Action::PutInSpace { space: id.clone(), on: true } }); ui.close(); }
                    }));
                    ui.menu_button(t("Take out a room"), |ui| for r in state.rooms.iter().filter(|r| state.space_children.get(id).is_some_and(|c| c.contains(&r.id))) {
                        if ui.button(&r.name).clicked() { out.push(Command::Room { room: r.id.clone(), action: Action::PutInSpace { space: id.clone(), on: false } }); ui.close(); }
                    });
                }
                Dialog::Section { tag, name, room } => {
                    use crate::backend::common::Action;
                    ui.heading(if tag.is_some() { t("Rename section") } else { t("New section") });
                    let field = entry(ui, t("Name"), name);
                    if ui.memory(|m| m.focused().is_none()) { field.request_focus(); }
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    let ready = !name.trim().is_empty();
                    if ui.add_enabled_ui(ready, |ui| primary(ui, t("Save"), 120.0)).inner || (enter && ready) {
                        let name = name.trim().to_owned();
                        out.push(Command::Common(match tag.take() { Some(tag) => Action::RenameSection { tag, name }, None => Action::AddSection { name, room: room.take() } }));
                        done = true;
                    }
                }
                Dialog::Profiles { known, current, name } => {
                    ui.heading(t("Other accounts"));
                    ui.label(t("Each account has its own window, keys and settings. You can use several at the same time."));
                    let mut open = None;
                    for profile in std::iter::once(&String::new()).chain(known.iter()) {
                        let label = if profile.is_empty() { t("Main account") } else { profile };
                        if profile == current { ui.horizontal(|ui| { ui.strong(label); ui.colored_label(palette(ui.ctx()).accent, t("Open here")); }); }
                        else if item(ui, Icon::Person, label, palette(ui.ctx()).text).clicked() { open = Some(profile.clone()); }
                    }
                    ui.separator();
                    entry(ui, t("Name for another account, like work"), name);
                    let fine = crate::profiles::plain(name.trim());
                    if !fine && !name.trim().is_empty() { ui.colored_label(palette(ui.ctx()).alert, t("Only letters, digits, - and _ work here.")); }
                    if ui.add_enabled_ui(fine, |ui| primary(ui, t("Add account"), 120.0)).inner { open = Some(name.trim().to_owned()); }
                    if let Some(profile) = open { out.push(Command::OpenProfile(profile)); done = true; }
                }
                Dialog::Date(text) => {
                    ui.heading(t("Go to a date"));
                    entry(ui, t("Year-month-day, like 2026-05-31"), text);
                    let ms = slash::date(text);
                    if ui.add_enabled_ui(ms.is_some(), |ui| primary(ui, t("Go"), 120.0)).inner && let Some(ms) = ms { out.push(Command::OpenDate { room: room.clone(), ms }); done = true; }
                }
                Dialog::Leave(id) => {
                    ui.heading(t("Leave this room?"));
                    ui.label(state.rooms.iter().find(|r| r.id == *id).map_or("", |r| &r.name));
                    ui.label(RichText::new(t("You may need an invitation to come back.")).color(p.muted));
                    if ui.button(RichText::new(t("Leave")).color(p.alert)).clicked() { out.push(Command::Leave(id.clone())); done = true; }
                }
                Dialog::Delete { event_id, thread } => {
                    ui.heading(t("Delete this message?"));
                    ui.label(t("It will be removed for everyone in the room."));
                    if ui.button(RichText::new(t("Delete")).color(p.alert)).clicked() { out.push(Command::Delete { event_id: event_id.clone(), thread: *thread }); done = true; }
                }
                Dialog::Person(id) => {
                    ui.set_max_height(ui.ctx().content_rect().height() - 120.0);
                    ScrollArea::vertical().show(ui, |ui| done |= self.person(ui, id, state, pics, out));
                }
                Dialog::Spotlight { text, at } => { closer = false; done = self.spotlight(ui, text, at, state, pics, out); }
                Dialog::Role { user, value, own } => {
                    ui.heading(t("Change this role?"));
                    let name = side::role(*value);
                    ui.label(tf("{} becomes: {}", &[&named(state, user), if name.is_empty() { t("Member") } else { name }]));
                    if *own { ui.colored_label(p.alert, t("You're giving up your own permissions. Only someone else can give them back.")); }
                    else if *value >= 100 { ui.colored_label(p.alert, t("Admins can't be demoted by other admins.")); }
                    if primary(ui, t("Change"), 120.0) { out.push(Command::Room { room: room.clone(), action: Action::UserLevel { user: user.clone(), value: *value } }); done = true; }
                }
                Dialog::Kick { user, reason, ban } => {
                    ui.heading(if *ban { t("Ban from room") } else { t("Remove from room") });
                    ui.label(named(state, user));
                    entry(ui, t("Reason (optional)"), reason);
                    if ui.button(RichText::new(if *ban { t("Ban") } else { t("Remove") }).color(p.alert)).clicked() {
                        let (room, user, reason) = (room.clone(), user.clone(), reason.trim().to_owned());
                        out.push(if *ban { Command::Ban { room, user, reason } } else { Command::Kick { room, user, reason } });
                        done = true;
                    }
                }
                Dialog::Sweep(user) => {
                    ui.heading(t("Delete their recent messages?"));
                    ui.label(tf("Everything {} wrote here recently is removed for everyone.", &[&named(state, user)]));
                    if ui.button(RichText::new(t("Delete")).color(p.alert)).clicked() { out.push(Command::Room { room: room.clone(), action: Action::RemoveMessages(user.clone()) }); done = true; }
                }
                Dialog::Forward { event_id, search, sent } => {
                    ui.heading(t("Forward to"));
                    entry(ui, t("Find a conversation"), search);
                    ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| for r in visible(state, None, Filter::All).into_iter().filter(|r| r.membership == Membership::Joined && r.name.to_lowercase().contains(&search.trim().to_lowercase())).take(40) {
                        let had = sent.contains(&r.id);
                        ui.horizontal(|ui| {
                            avatar(ui, &r.id, &r.name, state.face(r), 28.0, pics);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let button = ui.add_enabled(!had, egui::Button::new(if had { t("Sent") } else { t("Send") }));
                                button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !had, format!("{} {}", t("Send"), r.name)));
                                if button.clicked() {
                                    out.push(Command::Compose { action: compose::Action::Forward { event_id: event_id.clone(), to: r.id.clone() }, reply_to: None, thread: false });
                                    sent.push(r.id.clone());
                                }
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(bidi::line(&r.name)).truncate()));
                            });
                        });
                    });
                }
                Dialog::Quit => {
                    ui.heading(t("Quit Tessera?"));
                    ui.label(t("You won't get messages or calls until it runs again."));
                    if primary(ui, t("Quit"), 120.0) { self.sure = true; ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close); done = true; }
                }
                Dialog::Report { event_id, reason } => {
                    ui.heading(if event_id.is_some() { t("Report this message") } else { t("Report this room") });
                    ui.label(t("The report goes to the people who run your homeserver."));
                    entry(ui, t("What's wrong with it?"), reason);
                    if ui.add_enabled_ui(!reason.trim().is_empty(), |ui| primary(ui, t("Send report"), 120.0)).inner {
                        let reason = reason.trim().to_owned();
                        out.push(Command::Room { room: room.clone(), action: match event_id { Some(id) => Action::ReportMessage { event_id: id.clone(), reason }, None => Action::ReportRoom(reason) } });
                        done = true;
                    }
                }
                Dialog::Picture(media) => {
                    ui.horizontal(|ui| { ui.add(egui::Label::new(&media.name).truncate()); if ui.button(t("Save")).clicked() { message::save(ui.ctx(), media); } });
                    let whole = egui::Id::unique("picture-whole");
                    let actual = ui.data(|d| d.get_temp::<bool>(whole)).unwrap_or(false);
                    let room = vec2(width, ui.ctx().content_rect().height() - 180.0);
                    let known = state.moving.iter().find(|m| m.0 == media.source);
                    if known.is_none() && matches!(media.mime.as_str(), "image/gif" | "image/webp" | "image/png" | "image/apng" | "") { out.push(Command::LoadMoving(media.source.clone())); }
                    if let Some(step) = known.and_then(|m| m.1.as_ref()) {
                        let texture = pics.step(ui.ctx(), &media.source, step);
                        ui.vertical_centered(|ui| ui.add(egui::Image::new(&texture).max_size(room)));
                    } else {
                        // The small one stands in until all of it is there.
                        let large = pics.get(ui.ctx(), &media.source, 4096);
                        let texture = large.or_else(|| pics.get(ui.ctx(), &media.source, 800));
                        if let Some(texture) = texture {
                            let clicked = if actual { ScrollArea::both().max_height(room.y).show(ui, |ui| ui.add(egui::Image::new(&texture).fit_to_original_size(1.0 / ui.ctx().pixels_per_point()).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::ZoomOut).clicked()).inner }
                                else { ui.vertical_centered(|ui| ui.add(egui::Image::new(&texture).max_size(room).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::ZoomIn).clicked()).inner };
                            if clicked { ui.data_mut(|d| d.insert_temp(whole, !actual)); }
                        } else { ui.vertical_centered(spinner); }
                    }
                }
                Dialog::Upload { paths, caption, thread, new } => {
                    ui.heading(if paths.len() == 1 { t("Send this file?") } else { t("Send these files?") });
                    ScrollArea::vertical().max_height(180.0).show(ui, |ui| paths.retain(|path| ui.horizontal(|ui| {
                        let keep = !ui.small_button("✕").clicked();
                        ui.add(egui::Label::new(path.file_name().unwrap_or_default().to_string_lossy()).truncate());
                        ui.label(RichText::new(size(path.metadata().map_or(0, |m| m.len()))).small().color(p.muted));
                        keep
                    }).inner));
                    let field = entry(ui, t("Caption (optional)"), caption);
                    // Enter sends right away, unless one of the buttons was chosen with the keyboard.
                    let elsewhere = ui.memory(|m| m.focused()).is_some_and(|f| f != field.id);
                    let enter = !elsewhere && !*new && ui.input(|i| i.key_pressed(Key::Enter));
                    if std::mem::take(new) { field.request_focus(); }
                    if paths.is_empty() { done = true; }
                    else if ui.add_enabled_ui(!state.blocked(), |ui| primary(ui, t("Send"), 120.0)).inner || enter && !state.blocked() {
                        let composer = if *thread { &mut self.thread } else { &mut self.main };
                        let mut reply_to = composer.reply.take().map(|r| r.0);
                        composer.focus = true;
                        // The caption and the reply belong to the first file.
                        for (i, path) in paths.drain(..).enumerate() { out.push(Command::Compose { action: compose::Action::File { path, caption: if i == 0 { caption.trim().into() } else { String::new() }, clean: state.settings.writing.clean_pictures }, reply_to: reply_to.take(), thread: *thread }); }
                        // Among older messages one wouldn't see how far they are.
                        if !*thread && state.timeline.focus.is_some() { out.push(Command::OpenRoom(state.timeline.room.clone())); }
                        done = true;
                    }
                }
                Dialog::Poll { question, answers, many, secret, thread } => {
                    ui.heading(t("New poll"));
                    entry(ui, t("Question"), question);
                    let count = answers.len();
                    let mut gone = None;
                    for (i, answer) in answers.iter_mut().enumerate() { ui.horizontal(|ui| {
                        ui.add(TextEdit::singleline(answer).hint_text(tf("Answer {}", &[&(i + 1).to_string()])).desired_width(width - 50.0).margin(Margin::symmetric(10, 7)));
                        if count > 2 && ui.small_button("✕").clicked() { gone = Some(i); }
                    }); }
                    if let Some(i) = gone { answers.remove(i); }
                    if count < 20 && ui.button(t("Add an answer")).clicked() { answers.push(String::new()); }
                    switch(ui, many, t("Allow several answers"), "");
                    switch(ui, secret, t("Hide results until the poll ends"), "");
                    let filled: Vec<String> = answers.iter().map(|a| a.trim().to_owned()).filter(|a| !a.is_empty()).collect();
                    if ui.add_enabled_ui(!question.trim().is_empty() && filled.len() >= 2, |ui| primary(ui, t("Start poll"), 120.0)).inner {
                        out.push(Command::Compose { action: compose::Action::Poll { question: question.trim().into(), max: if *many { filled.len() as u32 } else { 1 }, answers: filled, secret: *secret }, reply_to: None, thread: *thread });
                        done = true;
                    }
                }
                Dialog::Place { at, label, thread } => {
                    ui.heading(t("Share a location"));
                    entry(ui, t("Latitude and longitude, like 52.2297, 21.0122"), at);
                    entry(ui, t("What's there? (optional)"), label);
                    let place = message::place(&format!("geo:{}", at.replace(' ', "")));
                    if ui.add_enabled_ui(place.is_some(), |ui| primary(ui, t("Send"), 120.0)).inner && let Some((lat, lon)) = place {
                        out.push(Command::Compose { action: compose::Action::Location { lat, lon, label: label.trim().into() }, reply_to: None, thread: *thread });
                        done = true;
                    }
                }
                Dialog::Stickers { thread } => {
                    ui.heading(t("Stickers"));
                    if !state.stickers.iter().any(|s| s.alone) { ui.label(RichText::new(t("There are no sticker packs in this room or your account.")).color(p.muted)); }
                    ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| ui.horizontal_wrapped(|ui| for sticker in state.stickers.iter().filter(|s| s.alone) {
                        let (rect, response) = ui.allocate_exact_size(vec2(86.0, 86.0), Sense::click());
                        match pics.get(ui.ctx(), &sticker.source, 128) {
                            Some(texture) => egui::Image::new(&texture).paint_at(ui, rect.shrink(4.0)),
                            None => { ui.painter().rect_filled(rect.shrink(4.0), 8, p.raised); }
                        }
                        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &sticker.name));
                        if response.on_hover_text(format!("{}\n{}", sticker.name, sticker.pack)).clicked() { out.push(Command::Compose { action: compose::Action::Sticker(sticker.clone()), reply_to: None, thread: *thread }); done = true; }
                    }));
                }
                Dialog::Export { format, media } => {
                    ui.heading(t("Export conversation"));
                    ui.label(t("The file won't be encrypted, so keep it somewhere safe."));
                    for (value, name) in [(Format::Html, t("Web page")), (Format::Text, t("Plain text")), (Format::Json, "JSON")] { ui.radio_value(format, value, name); }
                    switch(ui, media, t("Include pictures and files"), "");
                    if primary(ui, t("Choose where to save"), 180.0) {
                        let end = match format { Format::Html => "html", Format::Text => "txt", Format::Json => "json" };
                        let (room, format, media) = (room.clone(), *format, *media);
                        picker::ask(ui.ctx(), picker::Kind::Save(format!("conversation.{end}")), move |mut paths| Some(picker::Choice::Do(Command::Room { room, action: Action::Export { path: paths.pop()?, format, media } })));
                        done = true;
                    }
                }
                Dialog::Help => {
                    ui.heading(t("Commands and shortcuts"));
                    ScrollArea::vertical().max_height(480.0).show(ui, |ui| {
                        egui::Grid::new("shortcuts").num_columns(2).spacing([18.0, 6.0]).show(ui, |ui| {
                            for (_, keys) in slash::keys() { for (keys, what) in keys { ui.label(RichText::new(keys).monospace()); ui.label(what); ui.end_row(); } }
                            for (name, takes, what) in slash::COMMANDS { ui.label(RichText::new(format!("/{name} {}", t(takes))).monospace()); ui.label(t(what)); ui.end_row(); }
                        });
                    });
                }
                Dialog::Tools { kind, key, content, state: as_state } => {
                    ui.heading(t("Developer tools"));
                    if ui.button(t("Show the state of this room")).clicked() { out.push(Command::Room { room: room.clone(), action: Action::AllState }); }
                    ui.separator();
                    ui.strong(t("Send a custom event"));
                    entry(ui, t("Event type"), kind);
                    switch(ui, as_state, t("Room state"), "");
                    if *as_state { entry(ui, t("State key"), key); }
                    ui.add(TextEdit::multiline(content).code_editor().desired_rows(8).desired_width(f32::INFINITY));
                    let valid = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(content).is_ok();
                    if !valid { ui.colored_label(p.alert, t("This isn't a valid JSON object.")); }
                    if ui.add_enabled_ui(valid && !kind.trim().is_empty(), |ui| primary(ui, t("Send"), 120.0)).inner { out.push(Command::Room { room: room.clone(), action: rooms::Action::SendRaw { kind: kind.trim().into(), state_key: as_state.then(|| key.clone()), content: content.clone() } }); }
                }
            }
            if closer {
                let mut top = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(corner, vec2(32.0, 32.0))));
                if side::shut(&mut top, Icon::Close, t("Close")) { done = true; }
            }
        });
        // Something inside may have opened another one.
        if matches!(self.dialog, Dialog::None) && !done && !modal.should_close() { self.dialog = dialog; }
        else if matches!(dialog, Dialog::Settings) { self.preferences.forget(); }
        let _ = account::RULES;
    }
}

/// Where a row of the search leads.
enum Way<'a> { Room(&'a RoomRow), Person(&'a MemberRow), Public, People, Join, New }

impl Interface {
    /// Finds conversations and people by name. The keyboard is enough for all of it. Returns whether something was chosen.
    fn spotlight(&mut self, ui: &mut Ui, text: &mut String, at: &mut usize, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) -> bool {
        let p = palette(ui.ctx());
        // Taken before the field sees them.
        let step = ui.input_mut(|i| i32::from(i.consume_key(egui::Modifiers::NONE, Key::ArrowDown)) - i32::from(i.consume_key(egui::Modifiers::NONE, Key::ArrowUp)));
        let id = egui::Id::unique("spotlight");
        let field = ui.horizontal(|ui| {
            let (spot, _) = ui.allocate_exact_size(vec2(28.0, 36.0), Sense::hover());
            icon::paint(ui.painter(), icon::within(spot, 24.0), Icon::Search, p.muted);
            ui.add(TextEdit::singleline(text).id(id).hint_text(t("Search")).font(FontId::proportional(17.0)).align(Align2::LEFT_CENTER).min_size(vec2(0.0, 36.0)).frame(Frame::new()).desired_width(f32::INFINITY))
        }).inner;
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        if !field.has_focus() { field.request_focus(); }
        let wanted = text.trim().to_lowercase();
        if field.changed() { *at = 0; if wanted.chars().count() > 1 { out.push(Command::FindPeople(text.trim().into())); } }
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
        ui.painter().hline(rect.x_range().expand(28.0), rect.center().y, Stroke::new(1.0, p.line));

        let mut groups: Vec<(&str, Vec<Way>)> = Vec::new();
        if wanted.is_empty() {
            let mut recent: Vec<&RoomRow> = state.rooms.iter().filter(|r| !r.is_space && r.membership == Membership::Joined).collect();
            recent.truncate(10);
            groups.push((t("Recent"), recent.into_iter().map(Way::Room).collect()));
        } else {
            let found: Vec<&RoomRow> = state.rooms.iter().filter(|r| r.name.to_lowercase().contains(&wanted) || r.id.to_lowercase() == wanted).collect();
            let pick = |test: &dyn Fn(&RoomRow) -> bool| found.iter().filter(|r| test(r)).take(12).map(|r| Way::Room(r)).collect::<Vec<_>>();
            groups.push((t("Rooms"), pick(&|r| !r.direct && !r.is_space)));
            let mut people = pick(&|r| r.direct);
            if wanted.chars().count() > 1 { people.extend(state.people_found.iter().filter(|m| !state.rooms.iter().any(|r| r.direct && r.partner.as_ref() == Some(&m.user_id))).take(8).map(Way::Person)); }
            groups.push((t("People"), people));
            groups.push((t("Spaces"), pick(&|r| r.is_space)));
            let mut ways = vec![Way::Public, Way::People];
            if text.trim().starts_with(['#', '!']) { ways.insert(0, Way::Join); }
            groups.push((t("Use what you typed to search"), ways));
        }
        groups.push((t("Other options"), vec![Way::New]));
        let count: usize = groups.iter().map(|g| g.1.len()).sum();
        *at = (*at as i32 + step).clamp(0, count.max(1) as i32 - 1) as usize;
        let mut chosen = None;
        let tall = (ui.ctx().content_rect().height() - 260.0).clamp(160.0, 460.0);
        ScrollArea::vertical().max_height(tall).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let mut i = 0;
            for (title, ways) in groups.iter().filter(|g| !g.1.is_empty()) {
                ui.add_space(10.0);
                ui.label(RichText::new(*title).small().color(p.muted).family(theme::bold_family()));
                for way in ways {
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                    if i == *at && step != 0 { response.scroll_to_me(None); }
                    let (label, more) = match way { Way::Room(r) => (r.name.clone(), if r.unread > 0 { r.unread.to_string() } else { String::new() }), Way::Person(m) => (m.name.clone(), m.user_id.clone()), Way::Public => (t("Public rooms").into(), String::new()), Way::People => (t("People").into(), String::new()), Way::Join => (tf("Join {}", &[text.trim()]), String::new()), Way::New => (t("Create new room").into(), String::new()) };
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == *at, &label));
                    if i == *at || response.hovered() { ui.painter().rect_filled(rect, 8, if i == *at { p.raised } else { p.hover }); }
                    let face = Rect::from_center_size(rect.left_center() + vec2(22.0, 0.0), vec2(24.0, 24.0));
                    match way {
                        Way::Room(r) => paint_face(ui, face, if r.is_space { 6.0 } else { 12.0 }, &r.id, &r.name, state.face(r), pics),
                        Way::Person(m) => paint_avatar(ui, face, &m.user_id, &m.name, m.avatar.as_deref(), pics),
                        Way::Public => icon::paint(ui.painter(), face, Icon::Explore, p.muted),
                        Way::People => icon::paint(ui.painter(), face, Icon::PersonAdd, p.muted),
                        Way::Join => icon::paint(ui.painter(), face, Icon::Right, p.muted),
                        Way::New => icon::paint(ui.painter(), face, Icon::Plus, p.muted),
                    }
                    let wide = line(ui, rect.left_center() + vec2(46.0, 0.0), rect.width() - 110.0, &bidi::line(&label), FontId::new(15.0, theme::medium_family()), p.text);
                    if !more.is_empty() { line(ui, rect.left_center() + vec2(54.0 + wide, 0.0), rect.width() - wide - 110.0, &more, FontId::proportional(13.0), p.muted); }
                    if i == *at { ui.painter().text(rect.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, "↵", FontId::proportional(14.0), p.muted); }
                    if response.clicked() || (i == *at && enter) { chosen = Some(way); }
                    i += 1;
                }
            }
        });
        let Some(way) = chosen else { return false };
        match way {
            Way::Room(r) if r.is_space => self.list.space = Some(r.id.clone()),
            Way::Room(r) => self.open(r.id.clone(), out),
            Way::Person(m) => out.push(Command::StartDirect(m.user_id.clone())),
            Way::Public => { self.dialog = Dialog::Directory { query: text.trim().into(), server: String::new() }; out.push(Command::Browse { query: text.trim().into(), server: String::new() }); }
            Way::People => self.dialog = Dialog::Direct(text.trim().into()),
            Way::Join => self.dialog = Dialog::Join(text.trim().into()),
            Way::New => self.dialog = Dialog::NewRoom { name: text.trim().into(), topic: String::new(), encrypted: true, public: false, space: false, video: false },
        }
        true
    }
}

fn listed(ui: &mut Ui, list: &[Listed], out: &mut Vec<Command>) -> bool {
    let (p, mut done) = (palette(ui.ctx()), false);
    ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| for found in list {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(if found.joined { t("Open") } else { t("Join") }).clicked() { out.push(Command::Join(found.address.clone())); done = true; }
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.add(egui::Label::new(&found.name).truncate());
                    let members = if found.members == 1 { t("1 member").into() } else { tf("{} members", &[&found.members.to_string()]) };
                    let kind = if found.space { format!("{}, ", t("Space")) } else { String::new() };
                    ui.add(egui::Label::new(RichText::new(format!("{kind}{members}  {}", found.topic.lines().next().unwrap_or_default())).small().color(p.muted)).truncate());
                });
            });
        });
    });
    if list.is_empty() { ui.label(RichText::new(t("No rooms found")).color(p.muted)); }
    done
}

/// What a message said before it was changed.
fn history(ui: &mut Ui, versions: &[(u64, String)], out: &mut Vec<Command>) {
    let p = palette(ui.ctx());
    let modal = modal(ui, "history").show(ui.ctx(), |ui| {
        ui.set_width(480.0);
        ui.heading(t("Earlier versions"));
        ScrollArea::vertical().max_height(420.0).show(ui, |ui| for (time, text) in versions.iter().rev() {
            ui.label(RichText::new(format!("{} {}", day(*time), clock(*time))).small().color(p.muted));
            ui.add(egui::Label::new(text).selectable(true).wrap());
            ui.separator();
        });
        ui.button(t("Close")).clicked()
    });
    if modal.inner || modal.should_close() { out.push(Command::ClearHistory); }
}

fn raw(ui: &mut Ui, title: &str, text: &str, out: &mut Vec<Command>) {
    let modal = modal(ui, "raw").show(ui.ctx(), |ui| {
        ui.set_width(640.0);
        ui.heading(title);
        ScrollArea::both().max_height(460.0).show(ui, |ui| ui.add(egui::Label::new(RichText::new(text).monospace()).selectable(true).extend()));
        ui.horizontal(|ui| { if ui.button(t("Copy")).clicked() { ui.ctx().copy_text(text.into()); } ui.button(t("Close")).clicked() }).inner
    });
    if modal.inner || modal.should_close() { out.push(Command::ClearRaw); }
}

fn widget_ask(ui: &mut Ui, ask: &WidgetAsk, out: &mut Vec<Command>) {
    modal(ui, "widget-ask").show(ui.ctx(), |ui| {
        ui.set_width(420.0);
        ui.heading(tf("Allow “{}”?", &[&ask.name]));
        ui.label(t("This widget would like to:"));
        ScrollArea::vertical().max_height(260.0).show(ui, |ui| for want in &ask.wants { ui.label(format!("• {want}")); });
        ui.horizontal(|ui| {
            if primary(ui, t("Allow"), 110.0) { out.push(Command::AnswerWidget(true)); }
            if ui.button(t("Don't allow")).clicked() { out.push(Command::AnswerWidget(false)); }
        });
    });
}

/// One page of a PDF file at a time.
fn reading(ui: &mut Ui, open: &Reading, pics: &mut Pictures, out: &mut Vec<Command>) {
    let area = ui.ctx().content_rect();
    let width = (area.width() - 60.0).min(900.0);
    let mut close = false;
    let turn = |out: &mut Vec<Command>, page: u32| out.push(Command::Read { media: open.media.clone(), page });
    let shown = modal(ui, "reading").show(ui.ctx(), |ui| {
        ui.set_width(width);
        ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close = icon_button(ui, Icon::Close, t("Close"), 32.0).clicked();
            if ui.button(t("Save")).clicked() { message::save(ui.ctx(), &open.media); }
            if open.pages > 1 {
                let (next, back) = (open.page + 1 < open.pages, open.page > 0);
                if ui.add_enabled(next, egui::Button::new(t("Next page"))).clicked() || next && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowRight)) { turn(out, open.page + 1); }
                ui.label(format!("{} / {}", open.page + 1, open.pages));
                if ui.add_enabled(back, egui::Button::new(t("Previous page"))).clicked() || back && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft)) { turn(out, open.page - 1); }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(&open.media.name).truncate()));
        }));
        let height = area.height() - 160.0;
        match (&open.picture, &open.failed) {
            (Some(picture), _) => {
                let texture = pics.upload(ui.ctx(), "call:pdf", picture);
                ScrollArea::vertical().id_salt(open.page).max_height(height).show(ui, |ui| ui.add(egui::Image::new(&texture).max_width(ui.available_width())));
            }
            (_, Some(why)) => { ui.colored_label(palette(ui.ctx()).alert, i18n::said(why)); }
            _ => { ui.vertical_centered(spinner); }
        }
    });
    if close || shown.should_close() { out.push(Command::CloseReading); }
}
