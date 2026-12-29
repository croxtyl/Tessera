//! The interface. Draws a [`State`] and returns the [`Command`]s it produced.
pub mod bidi;
mod call;
mod composer;
mod dialogs;
mod effects;
pub mod emoji;
mod icon;
pub mod maths;
mod message;
mod picker;
mod preferences;
pub mod rich;
mod room;
mod side;
pub mod theme;

use crate::{backend::Command, i18n::{self, t, tf}, links, model::*, settings::Look, spelling::Spelling};
use chrono::{Local, TimeZone};
use composer::Composer;
use dialogs::Dialog;
use icon::Icon;
use message::{Desk, message, timeline};
use side::Side;
use std::{collections::HashMap, sync::atomic::{AtomicBool, Ordering}};
use egui::{class::HasClasses, TextureHandle, TextureOptions, Align, Align2, CentralPanel, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, vec2};
use theme::palette;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Filter { #[default] All, Unread, People, Rooms, Favourites, Invites }

#[derive(Default)]
pub struct Interface {
    homeserver: String, user: String, password: String, token: String, registering: bool,
    space: Option<String>, search: String, filter: Filter,
    main: Composer, thread: Composer,
    read: [Option<(String, String)>; 2],
    side: Side, dialog: Dialog, looking: side::Looking,
    preferences: preferences::Page, room: room::Page, stage: call::Stage,
    spelling: Spelling, book: Option<(String, Option<String>)>,
    applied: Option<crate::settings::Settings>, asked: bool,
    textures: HashMap<String, (u64, TextureHandle)>,
    /// Pictures whose pixels aren't needed any more.
    drawn: Vec<String>,
    /// What is being written elsewhere: by room, and by the first message of a thread.
    drafts: HashMap<String, Composer>, side_drafts: HashMap<String, Composer>,
    /// The room and the thread that the message boxes belong to.
    place: (String, String), again: String, digits: String, effects: effects::Show,
    /// The user wants to quit, and said so twice.
    sure: bool,
    /// Not now, said about verifying this session.
    later: bool,
    /// The room, how many messages are pinned there, and which of them the banner shows.
    pin: (String, usize, usize),
}

/// Pictures that are ready to draw, and the ones to ask for.
struct Pictures<'a> { state: &'a State, textures: &'a mut HashMap<String, (u64, TextureHandle)>, drawn: &'a mut Vec<String>, wanted: Vec<(String, u32)>, /** Asks for nothing, while something out of sight is measured. */ quiet: bool, now: u64 }

impl Pictures<'_> {
    fn get(&mut self, ctx: &egui::Context, source: &str, size: u32) -> Option<TextureHandle> {
        let key = picture_key(source, size);
        match self.state.pictures.get(&*key) {
            Some(Picture::Ready(frame)) => { frame.touch(self.now); let texture = self.upload(ctx, &key, frame); self.drawn.push(key.into_owned()); Some(texture) }
            // Without its texture, as in a new window, it is loaded again.
            Some(Picture::Drawn(frame)) if let Some((_, texture)) = self.textures.get(&*key) => { frame.touch(self.now); Some(texture.clone()) }
            Some(Picture::Loading) => self.textures.get(&*key).map(|t| t.1.clone()),
            Some(Picture::Failed(at)) if self.now.saturating_sub(*at) < RETRY_MS => None,
            _ => { if !self.quiet && !source.is_empty() && !self.wanted.iter().any(|w| w.0 == source && picture_key(&w.0, w.1) == key) { self.wanted.push((source.into(), size)); } None }
        }
    }

    /// The step of an animation that is due. Drawing it is what keeps it going.
    fn step(&mut self, ctx: &egui::Context, source: &str, step: &Moving) -> TextureHandle { step.touch(self.now); self.upload(ctx, &format!("moving:{source}"), step) }

    fn upload(&mut self, ctx: &egui::Context, key: &str, frame: &crate::model::Frame) -> TextureHandle {
        if let Some((serial, texture)) = self.textures.get(key) && *serial == frame.serial { return texture.clone(); }
        let size = [frame.width as usize, frame.height as usize];
        // Video has no transparent parts, and there are many of its pictures.
        let image = if key.starts_with("call:") { egui::ColorImage::from_rgba_premultiplied(size, &frame.pixels) } else { egui::ColorImage::from_rgba_unmultiplied(size, &frame.pixels) };
        if let Some((serial, texture)) = self.textures.get_mut(key) { texture.set(image, TextureOptions::LINEAR); *serial = frame.serial; return texture.clone(); }
        let texture = ctx.load_texture(key, image, TextureOptions::LINEAR);
        self.textures.insert(key.into(), (frame.serial, texture.clone()));
        texture
    }
}

/// Where the user wants to be, if that isn't where the computer is.
static ZONE: std::sync::RwLock<Option<chrono_tz::Tz>> = std::sync::RwLock::new(None);
static CLOCK_24H: AtomicBool = AtomicBool::new(true);

impl Interface {
    pub fn new() -> Self { Self { homeserver: "matrix.org".into(), ..Self::default() } }

    /// The pictures that were handed to the graphics card, for [`State::release`].
    pub fn drawn(&mut self) -> Vec<String> { std::mem::take(&mut self.drawn) }

    /// Forgets what belonged to a window that is gone.
    pub fn new_window(&mut self) { self.textures.clear(); self.applied = None; self.stage.told = None; }

    pub fn show(&mut self, ui: &mut Ui, state: &State) -> Vec<Command> {
        let mut out = Vec::new();
        self.apply(ui.ctx(), &state.settings);
        match state.screen {
            Screen::Starting => { CentralPanel::default().show(ui, |ui| ui.centered_and_justified(spinner)); }
            Screen::SignedOut => {
                // Nothing of the last account stays behind.
                self.later = false;
                if !self.place.0.is_empty() { (self.drafts, self.side_drafts, self.main, self.thread, self.place) = Default::default(); }
                self.sign_in(ui, state, &mut out);
            }
            Screen::Main => self.main(ui, state, &mut out),
        }
        if let Some(link) = &state.link { linking(ui, link, state.screen != Screen::Main, &mut self.digits, &mut out); }
        out
    }

    fn apply(&mut self, ctx: &egui::Context, settings: &crate::settings::Settings) {
        if self.applied.as_ref() == Some(settings) { return; }
        ctx.set_theme(match settings.look { Look::System => egui::ThemePreference::System, Look::Dark => egui::ThemePreference::Dark, Look::Light => egui::ThemePreference::Light });
        // Leaves zooming alone until it is set here.
        if self.applied.as_ref().map_or(settings.zoom != 1.0, |a| a.zoom != settings.zoom) { ctx.set_zoom_factor(settings.zoom.clamp(0.6, 2.5)); }
        let look = |s: &crate::settings::Settings| (s.colours.clone(), s.font.clone());
        if self.applied.as_ref().map_or_else(|| look(settings) != Default::default(), |a| look(a) != look(settings)) { theme::choose(ctx, &settings.colours, &settings.font); }
        // Such a theme is either dark or light.
        if let Some((_, dark, _)) = theme::read(&settings.colours) { ctx.set_theme(if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light }); }
        *ZONE.write().unwrap() = settings.view.zone.parse().ok();
        ctx.send_viewport_cmd(egui::ViewportCommand::ContentProtected(settings.shy));
        i18n::set(&settings.language);
        CLOCK_24H.store(settings.clock_24h, Ordering::Relaxed);
        self.applied = Some(settings.clone());
    }

    /// Looks for dictionaries once per choice, as it reads folders.
    fn dictionary(&mut self, chosen: &str) -> Option<String> {
        if self.book.as_ref().is_none_or(|b| b.0 != chosen) { self.book = Some((chosen.into(), crate::spelling::choice(chosen))); }
        self.book.as_ref().and_then(|b| b.1.clone())
    }

    /// Goes where a link leads, inside the app if it is about Matrix.
    fn follow(&mut self, ctx: &egui::Context, link: &str, state: &State, out: &mut Vec<Command>) {
        let known = |id: &str| state.rooms.iter().any(|r| r.id == id);
        // Notifications name the room itself.
        let target = if link.starts_with('!') { Some(links::Target::Room(link.into())) } else { links::target(link) };
        match target {
            Some(links::Target::Person(id)) => self.dialog = Dialog::Person(id),
            Some(links::Target::Room(id)) if known(&id) => self.open(id, out),
            Some(links::Target::Message { room, event_id }) if known(&room) => out.push(Command::OpenAt { room, event_id }),
            Some(links::Target::Room(id) | links::Target::Message { room: id, .. }) => self.dialog = Dialog::Join(id),
            None if links::safe(link) => ctx.open_url(egui::OpenUrl::new_tab(link)),
            None => {}
        }
    }

    fn open(&mut self, room: String, out: &mut Vec<Command>) {
        if matches!(self.side, Side::Pinned | Side::Threads | Side::Search) { self.side = Side::None; }
        out.push(Command::OpenRoom(room));
    }

    /// Every conversation has its own message box. What was written in the others waits there.
    fn turn(&mut self, ui: &Ui, state: &State, out: &mut Vec<Command>) {
        let (room, thread) = (&state.timeline.room, state.thread.as_ref().map_or("", |t| &t.0));
        if self.place.1 != thread {
            let old = std::mem::replace(&mut self.thread, self.side_drafts.remove(thread).unwrap_or_default());
            let root = std::mem::replace(&mut self.place.1, thread.to_owned());
            if !root.is_empty() && !old.is_empty() { self.side_drafts.insert(root, old); }
        }
        if self.place.0 != *room {
            let new = self.drafts.remove(room).map(|mut c| { c.focus = true; c }).unwrap_or_else(|| Composer::restored(state.timeline.draft.as_deref().unwrap_or_default()));
            let mut old = std::mem::replace(&mut self.main, new);
            let left = std::mem::replace(&mut self.place.0, room.clone());
            if !left.is_empty() && state.rooms.iter().any(|r| r.id == left) {
                old.keep(&left, None, out);
                if !old.is_empty() { self.drafts.insert(left, old); }
            }
        } else if !room.is_empty() { self.main.keep(room, Some(ui.input(|i| i.time)), out); }
    }

    /// Sends one receipt for each new last message the user can actually see.
    fn mark_read(&mut self, state: &State, view: &Timeline, thread: bool, seen: bool, out: &mut Vec<Command>) {
        if !seen || !state.focused { return; }
        let last = view.rows.iter().rev().find_map(|r| match r { Row::Message(m) => m.event_id.clone(), _ => None });
        let Some(last) = last.map(|id| (view.room.clone(), id)) else { return };
        let read = &mut self.read[usize::from(thread)];
        if read.as_ref() != Some(&last) { *read = Some(last); out.push(Command::MarkRead { thread }); }
    }

    fn sign_in(&mut self, ui: &mut Ui, state: &State, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        CentralPanel::default().frame(Frame::new().fill(p.page)).show(ui, |ui| {
            let (width, whole) = (380.0, ui.max_rect());
            ui.painter().add(egui::Shape::gradient_rect(whole, egui::Direction::TopDown, [p.page, p.tint]));
            let card = Rect::from_center_size(whole.center(), vec2(width + 100.0, if self.registering { 640.0 } else { 586.0 })).intersect(whole.shrink(8.0));
            ui.painter().rect(card, 12, p.page, Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
            ui.scope_builder(egui::UiBuilder::new().max_rect(card.shrink2(vec2(50.0, 32.0))), |ui| ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                mark(ui, 48.0);
                ui.add_space(16.0);
                ui.heading(if self.registering { t("Create an account") } else { t("Sign in to Matrix") });
                ui.label(RichText::new(if self.registering { t("Pick the homeserver that will keep your account.") } else { t("Use an account from any homeserver.") }).color(p.muted));
                ui.add_space(12.0);
                let field = |ui: &mut Ui, label: &str, value: &mut String, secret: bool| {
                    let label = ui.label(RichText::new(label).small().color(p.muted));
                    ui.add(TextEdit::singleline(value).password(secret).desired_width(width).margin(Margin::symmetric(10, 8))).labelled_by(label.id)
                };
                let server = field(ui, t("Homeserver"), &mut self.homeserver, false);
                let homeserver = self.homeserver.trim().to_owned();
                let wide = |ui: &mut Ui, label: &str| ui.add_enabled(!state.busy && !homeserver.is_empty(), egui::Button::new(label).min_size(vec2(width, 40.0))).clicked();
                if self.registering {
                    if server.changed() { self.asked = false; }
                    match state.sign_up.as_ref().filter(|_| self.asked) {
                        None => if ui.add_enabled_ui(!state.busy && !homeserver.is_empty(), |ui| primary(ui, if state.busy { t("Asking the server…") } else { t("Continue") }, width)).inner { self.asked = true; out.push(Command::LookUp(homeserver.clone())); },
                        Some(SignUp::Browser) => {
                            ui.label(t("This server creates accounts on its website."));
                            if ui.add_enabled_ui(!state.busy, |ui| primary(ui, t("Continue in browser"), width)).inner { out.push(Command::SignInWithBrowser { homeserver: homeserver.clone(), create: true }); }
                        }
                        Some(way) => {
                            field(ui, t("Username"), &mut self.user, false);
                            field(ui, t("Password"), &mut self.password, true);
                            if *way == SignUp::Token { field(ui, t("Registration token"), &mut self.token, false); }
                            if let SignUp::Terms(terms) = way { ui.horizontal_wrapped(|ui| { ui.label(t("By continuing you accept:")); for (name, url) in terms { if links::safe(url) { ui.hyperlink_to(name, url); } else { ui.label(name); } } }); }
                            let ready = !state.busy && !self.user.trim().is_empty() && self.password.chars().count() >= 8 && (*way != SignUp::Token || !self.token.trim().is_empty());
                            if !self.password.is_empty() && self.password.chars().count() < 8 { ui.label(RichText::new(t("Use at least 8 characters.")).small().color(p.muted)); }
                            ui.add_space(6.0);
                            if ui.add_enabled_ui(ready, |ui| primary(ui, if state.busy { t("Creating your account…") } else { t("Create account") }, width)).inner {
                                out.push(Command::SignUp { homeserver: homeserver.clone(), user: self.user.trim().into(), password: std::mem::take(&mut self.password), token: self.token.trim().into() });
                            }
                        }
                    }
                    if ui.add_enabled(!state.busy, egui::Button::new(t("I already have an account")).frame(false)).clicked() { self.registering = false; }
                } else {
                    field(ui, t("Username"), &mut self.user, false);
                    let last = field(ui, t("Password"), &mut self.password, true);
                    ui.add_space(10.0);
                    let ready = !state.busy && !homeserver.is_empty() && !self.user.trim().is_empty() && !self.password.is_empty();
                    let enter = last.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    let clicked = ui.add_enabled_ui(ready, |ui| primary(ui, if state.busy { t("Signing in…") } else { t("Sign in") }, width)).inner;
                    if ready && (clicked || enter) { out.push(Command::SignIn { homeserver: homeserver.clone(), user: self.user.trim().into(), password: std::mem::take(&mut self.password) }); }
                    if wide(ui, t("Continue in browser")) { out.push(Command::SignInWithBrowser { homeserver: homeserver.clone(), create: false }); }
                    if wide(ui, t("Sign in with a code")) { out.push(Command::SignInWithCode(homeserver.clone())); }
                    if ui.add_enabled(!state.busy, egui::Button::new(t("Create an account")).frame(false)).clicked() { self.registering = true; self.asked = false; }
                }
                if state.busy && ui.button(t("Cancel")).clicked() { out.push(Command::CancelSignIn); }
                if let Some(error) = &state.error { ui.add_space(6.0); ui.colored_label(p.alert, i18n::said(error)); }
            }));
        });
    }

    fn main(&mut self, ui: &mut Ui, state: &State, out: &mut Vec<Command>) {
        self.password.clear();
        let mut textures = std::mem::take(&mut self.textures);
        // Forget what the backend has dropped, and video of finished calls.
        textures.retain(|k, _| state.pictures.contains_key(k) || ((state.call.is_some() || state.playback.is_some() || state.reading.is_some()) && k.starts_with("call:")) || k.strip_prefix("moving:").is_some_and(|k| state.moving.iter().any(|m| m.0 == k)));
        let mut drawn = std::mem::take(&mut self.drawn);
        let mut pics = Pictures { state, textures: &mut textures, drawn: &mut drawn, wanted: Vec::new(), quiet: false, now: now_ms() };
        self.turn(ui, state, out);
        for choice in picker::chosen() { match choice {
            picker::Choice::Do(command) => out.push(command),
            // Not into another conversation that was opened in the meantime.
            picker::Choice::Upload { room, paths, thread } => if room == state.timeline.room { self.dialog = Dialog::upload(paths, thread); },
        } }
        self.stage.now.clear();
        self.shortcuts(ui, state, out);
        if let Some(text) = &state.copy { ui.ctx().copy_text(text.clone()); out.push(Command::Copied); }
        if let Some(Ask::Link(link)) = &state.ask { out.push(Command::ClearAsk); self.follow(ui.ctx(), link, state, out); }
        self.layout(ui, state, &mut pics, out);
        self.stage.tell(state.call.is_some(), out);
        self.dialogs(ui, state, &mut pics, out);
        out.extend(pics.wanted.into_iter().map(|(source, size)| Command::LoadPicture { source, size }));
        (self.textures, self.drawn) = (textures, drawn);
    }

    fn shortcuts(&mut self, ui: &mut Ui, state: &State, out: &mut Vec<Command>) {
        use egui::Modifiers as M;
        let key = |m, k| ui.input_mut(|i| i.consume_key(m, k));
        if key(M::COMMAND, Key::K) { ui.memory_mut(|m| m.request_focus(egui::Id::unique("room-search"))); }
        if key(M::COMMAND, Key::F) && !state.timeline.room.is_empty() { self.side = Side::Search; self.looking.focus = true; }
        if key(M::COMMAND, Key::Comma) { self.preferences = preferences::Page::open(state); self.dialog = Dialog::Settings; out.push(Command::Account(crate::backend::account::Action::Load)); }
        if key(M::COMMAND, Key::Slash) { self.dialog = Dialog::Help; }
        // The more keys, the earlier: these would match the ones with fewer as well.
        if key(M::COMMAND | M::SHIFT, Key::U) && !state.timeline.room.is_empty() { Self::pick_files(ui.ctx(), &state.timeline.room, false); }
        if key(M::COMMAND | M::ALT, Key::H) { self.space = None; }
        if key(M::COMMAND, Key::Period) && !state.timeline.room.is_empty() { self.side = if self.side == Side::None { Side::Info } else { Side::None }; }
        if key(M::COMMAND, Key::Q) { ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("quit"), true)); ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close); }
        if let Some(call) = &state.call {
            if key(M::COMMAND, Key::D) { out.push(Command::MuteMicrophone(call.mic)); }
            if key(M::COMMAND, Key::E) { out.push(Command::Camera(!call.camera)); }
        }
        if key(M::SHIFT, Key::Escape) { out.extend(state.rooms.iter().filter(|r| r.unread > 0 || r.marked_unread).map(|r| Command::MarkUnread { room: r.id.clone(), on: false })); }
        let fresh = if key(M::ALT | M::SHIFT, Key::ArrowDown) { 1 } else if key(M::ALT | M::SHIFT, Key::ArrowUp) { -1 } else { 0isize };
        if fresh != 0 {
            let shown = visible(state, self.space.as_deref(), &self.search, self.filter);
            let now = shown.iter().position(|r| r.id == state.timeline.room).map_or(-1, |i| i as isize);
            let news = |r: &RoomRow| r.unread > 0 || r.marked_unread;
            let next = if fresh > 0 { shown.iter().skip((now + 1) as usize).find(|r| news(r)) } else { shown.iter().take(now.max(0) as usize).rev().find(|r| news(r)) };
            if let Some(room) = next { self.open(room.id.clone(), out); }
        }
        let step = if key(M::ALT, Key::ArrowDown) { 1 } else if key(M::ALT, Key::ArrowUp) { -1 } else { 0isize };
        if step != 0 {
            let shown = visible(state, self.space.as_deref(), &self.search, self.filter);
            let now = shown.iter().position(|r| r.id == state.timeline.room).map_or(0, |i| i as isize + step);
            if let Some(room) = usize::try_from(now).ok().and_then(|i| shown.get(i)) { self.open(room.id.clone(), out); }
        }
        if state.timeline.room.is_empty() || !matches!(self.dialog, Dialog::None) { return; }
        let dropped: Vec<_> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_owned()).filter(|p| p.is_absolute()).collect());
        let pasted = ui.input(|i| i.events.iter().find_map(|e| if let egui::Event::PasteImage(image) = e { Some(image.clone()) } else { None }));
        let thread = ui.memory(|m| m.has_focus(egui::Id::unique(("composer-text", true))));
        let paths = match pasted.map(|image| crate::backend::keep_pasted(image.resolution(), image.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect())) {
            Some(Ok(path)) => vec![path],
            Some(Err(e)) => { tracing::warn!("couldn't paste a picture: {e:#}"); dropped }
            None => dropped,
        };
        if !paths.is_empty() { self.dialog = Dialog::upload(paths, thread); }
    }

    pub(super) fn pick_files(ctx: &egui::Context, room: &str, thread: bool) {
        let room = room.to_owned();
        picker::ask(ctx, picker::Kind::OpenSeveral, move |paths| Some(picker::Choice::Upload { room, paths, thread }));
    }

    /// Asks before the program ends. False if that isn't wanted or already happened.
    pub fn hold_quit(&mut self, state: &State) -> bool {
        if !state.settings.warn_quit || state.screen != Screen::Main || std::mem::take(&mut self.sure) { return false; }
        self.dialog = Dialog::Quit;
        true
    }

    fn layout(&mut self, ui: &mut Ui, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        if state.connection != Connection::Online || state.error.is_some() || state.notice.is_some() {
            Panel::top("status").frame(Frame::new().fill(p.raised).inner_margin(Margin::symmetric(14, 6))).show(ui, |ui| ui.horizontal_wrapped(|ui| {
                if let Some(error) = &state.error {
                    ui.colored_label(p.alert, i18n::said(error));
                    if ui.small_button(t("Dismiss")).clicked() { out.push(Command::ClearError); }
                } else if let Some(notice) = &state.notice {
                    ui.colored_label(p.good, i18n::said(notice));
                    if ui.small_button(t("Dismiss")).clicked() { out.push(Command::ClearNotice); }
                } else if state.connection == Connection::Offline { ui.label(t("You're offline. Messages will be sent when the connection returns.")); }
                else { spinner(ui); ui.label(t("Connecting…")); }
            }));
        }
        if let Some((version, page)) = &state.update {
            Panel::top("update").frame(Frame::new().fill(p.tint).inner_margin(Margin::symmetric(14, 6))).show(ui, |ui| ui.horizontal_wrapped(|ui| {
                ui.label(tf("Tessera {} is out.", &[version]));
                if ui.small_button(t("Open the download page")).clicked() { ui.ctx().open_url(egui::OpenUrl::new_tab(page)); }
                if ui.small_button(t("Dismiss")).clicked() { out.push(Command::ClearUpdate); }
            }));
        }
        if let Some((_, user)) = &state.unsure {
            Panel::top("unsure").frame(Frame::new().fill(p.tint).inner_margin(Margin::symmetric(14, 6))).show(ui, |ui| ui.horizontal_wrapped(|ui| {
                ui.label(tf("Nobody called {} could be found. Is the address right?", &[user]));
                if ui.small_button(t("Invite anyway")).clicked() { out.push(Command::InviteAnyway(true)); }
                if ui.small_button(t("Cancel")).clicked() { out.push(Command::InviteAnyway(false)); }
            }));
        }
        if state.unverified && !self.later {
            Panel::top("unverified").frame(Frame::new().fill(p.accent.gamma_multiply(0.25)).inner_margin(Margin::symmetric(14, 6))).show(ui, |ui| ui.horizontal_wrapped(|ui| {
                ui.label(t("Verify this session to read older messages and show others it's yours."));
                if ui.small_button(t("Verify with another session")).clicked() { out.push(Command::Verify(None)); }
                if ui.small_button(t("Use key")).on_hover_text(t("Recovery key")).clicked() { self.show_settings(preferences::Page::security(state), out); }
                if ui.small_button(t("Later")).clicked() { self.later = true; }
            }));
        }
        if let Some(new) = state.new_devices.first() {
            Panel::top("new-session").frame(Frame::new().fill(p.accent.gamma_multiply(0.25)).inner_margin(Margin::symmetric(14, 6))).show(ui, |ui| ui.horizontal_wrapped(|ui| {
                ui.label(tf("Someone signed in to your account: {}. Was that you?", &[if new.name.is_empty() { &new.id } else { &new.name }])).on_hover_text(format!("{}  {}", new.id, new.address));
                if ui.small_button(t("Verify")).clicked() { out.push(Command::VerifySession(new.id.clone())); }
                if ui.small_button(t("Yes, that was me")).clicked() { out.push(Command::AcceptSessions); }
                if ui.small_button(RichText::new(t("No")).color(p.alert)).clicked() {
                    self.preferences = preferences::Page::sessions(state);
                    self.dialog = Dialog::Settings;
                    out.extend([Command::Account(crate::backend::account::Action::Load), Command::Account(crate::backend::account::Action::LoadDevices)]);
                }
            }));
        }
        Panel::left("spaces").resizable(false).exact_size(68.0).frame(Frame::new().fill(p.rail).inner_margin(Margin::symmetric(14, 14))).show(ui, |ui| self.rail(ui, state, pics, out));
        Panel::left("rooms").default_size(340.0).size_range(240.0..=460.0).frame(Frame::new().fill(p.side)).show(ui, |ui| self.rooms(ui, state, pics, out));
        if let Some(call) = state.call.as_ref().filter(|c| c.room != state.timeline.room) { self.floating_call(ui, call, state, pics, out); }
        let Some(room) = state.rooms.iter().find(|r| r.id == state.timeline.room) else {
            CentralPanel::default().show(ui, |ui| ui.centered_and_justified(|ui| ui.label(RichText::new(t("Pick a conversation to start reading")).color(p.muted))));
            return;
        };
        Panel::top("room-header").exact_size(64.0).frame(Frame::new().fill(p.page).inner_margin(Margin { left: 18, right: 12, top: 0, bottom: 0 })).show(ui, |ui| self.header(ui, room, state, pics, out));
        if let Some(call) = state.call.as_ref().filter(|c| c.room == room.id) {
            let full = self.stage.full;
            let tall = if full { ui.available_height() } else if room.video { (ui.available_height() * 0.62).max(300.0) } else { 300.0 };
            let panel = Panel::top(egui::Id::unique(("call", self.stage.full))).frame(Frame::new().fill(theme::DARK.page).inner_margin(Margin::same(12)));
            let panel = if self.stage.full { panel.exact_size(tall) } else { panel.resizable(true).default_size(tall).size_range(160.0..=900.0) };
            panel.show(ui, |ui| self.stage.show(ui, call, state, pics, out));
            if self.stage.full { return; }
        }
        if room.membership != Membership::Joined {
            CentralPanel::default().show(ui, |ui| ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.3);
                avatar(ui, &room.id, &room.name, state.face(room), 80.0, pics);
                ui.add_space(8.0);
                ui.heading(bidi::line(&room.name));
                if room.membership == Membership::Knocked { ui.label(t("You asked to join. Someone in the room has to let you in.")); }
                else {
                    ui.label(t("You've been invited to this room."));
                    if primary(ui, t("Accept"), 180.0) { out.push(Command::Join(room.id.clone())); }
                }
                if ui.button(if room.membership == Membership::Knocked { t("Take back the request") } else { t("Decline") }).clicked() { out.push(Command::Leave(room.id.clone())); }
            }));
            return;
        }
        let mut link = None;
        // Where two don't fit next to each other, what was opened last has all the room until it is closed.
        let alone = ui.available_width() < 560.0 && (state.thread.is_some() || self.side != Side::None);
        if let Some((_, thread)) = &state.thread {
            aside(ui, alone, Panel::right("thread").default_size(380.0).size_range(300.0..=600.0), Frame::new().fill(p.side), |ui| {
                Panel::top("thread-title").exact_size(64.0).frame(Frame::new().inner_margin(Margin { left: 16, right: 12, top: 0, bottom: 0 })).show(ui, |ui| if side::title(ui, t("Thread")) { out.push(Command::CloseThread); });
                self.composer(ui, true, t("Reply to thread…"), state, pics, out);
                let seen = timeline(ui, thread, &mut Desk { pics, out, composer: &mut self.thread, dialog: &mut self.dialog, link: &mut link, thread: true });
                self.mark_read(state, thread, true, seen, out);
            });
        } else if self.side != Side::None {
            aside(ui, alone, Panel::right("side").default_size(340.0).size_range(260.0..=520.0), Frame::new().fill(p.side), |ui| self.side(ui, room, state, pics, &mut link, out));
        }
        // A room about its call opens at its door.
        if room.video && state.call.as_ref().is_none_or(|c| c.room != room.id) {
            Panel::top("lobby").frame(Frame::new().fill(theme::DARK.page).inner_margin(Margin::same(20))).show(ui, |ui| ui.vertical_centered(|ui| {
                let names = room.in_call.iter().map(|u| named(state, u)).collect::<Vec<_>>().join(", ");
                ui.label(RichText::new(if names.is_empty() { t("Nobody is here yet").to_owned() } else { tf("In the call: {}", &[&names]) }).color(theme::DARK.text));
                ui.add_space(6.0);
                if primary(ui, t("Join with video"), 180.0) { self.dialog = Dialog::None; out.push(Command::StartCall { room: room.id.clone(), video: true }); }
            }));
        }
        if !alone { CentralPanel::default().frame(Frame::new().fill(p.page)).show(ui, |ui| {
            self.composer(ui, false, if room.encrypted { t("Send a message…") } else { t("Send an unencrypted message…") }, state, pics, out);
            if !state.timeline.typing.is_empty() && state.settings.view.typing {
                Panel::bottom("typing").show_separator_line(false).frame(Frame::new().inner_margin(Margin { left: 64, right: 18, top: 0, bottom: 4 })).show(ui, |ui| ui.label(RichText::new(typing(&state.timeline.typing)).small().color(p.muted)));
            }
            for changed in &state.changed {
                Panel::bottom(egui::Id::unique(("identity", &changed.user_id))).show_separator_line(false).frame(Frame::new().fill(if changed.verified { p.alert } else { p.accent }.gamma_multiply(0.2)).inner_margin(Margin::symmetric(16, 8))).show(ui, |ui| ui.horizontal_wrapped(|ui| {
                    ui.label(tf(if changed.verified { "The identity of {} was reset, although you had verified it. Verify them again, or go on without that." } else { "The identity of {} was reset. Ask them about it if you didn't expect that." }, &[&changed.name])).on_hover_text(&changed.user_id);
                    if ui.small_button(t("Verify")).clicked() { out.push(Command::Verify(Some(changed.user_id.clone()))); }
                    if ui.small_button(if changed.verified { t("Go on without verification") } else { t("OK") }).clicked() { out.push(Command::AcceptIdentity(changed.user_id.clone())); }
                }));
            }
            self.banner(ui, room, state, out);
            let seen = timeline(ui, &state.timeline, &mut Desk { pics, out, composer: &mut self.main, dialog: &mut self.dialog, link: &mut link, thread: false });
            self.mark_read(state, &state.timeline, false, seen, out);
            self.effects.watch(state, ui.input(|i| i.time));
            self.effects.paint(ui, ui.max_rect());
        }); }
        if let Some(link) = link { self.follow(ui.ctx(), &link, state, out); }
    }

    fn show_settings(&mut self, page: preferences::Page, out: &mut Vec<Command>) {
        self.preferences = page;
        self.dialog = Dialog::Settings;
        out.push(Command::Account(crate::backend::account::Action::Load));
    }

    fn rail(&mut self, ui: &mut Ui, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        ui.spacing_mut().item_spacing.y = 8.0;
        let name = if state.me.name.is_empty() { &state.me.user_id } else { &state.me.name };
        let me = spot(ui, name, false, |ui, rect| paint_avatar(ui, rect, &state.me.user_id, name, state.me.avatar.as_deref(), pics));
        egui::Popup::menu(&me).show(|ui| {
            ui.set_min_width(230.0);
            Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.label(RichText::new(bidi::line(name)).family(theme::bold_family()));
                ui.label(RichText::new(&state.me.user_id).small().color(p.muted));
            });
            ui.separator();
            if item(ui, Icon::Settings, t("Settings"), p.text).clicked() { self.show_settings(preferences::Page::open(state), out); ui.close(); }
            if item(ui, Icon::Devices, t("Sessions"), p.text).clicked() { self.show_settings(preferences::Page::sessions(state), out); out.push(Command::Account(crate::backend::account::Action::LoadDevices)); ui.close(); }
            if item(ui, Icon::People, t("Other accounts"), p.text).clicked() { self.dialog = Dialog::Profiles { known: crate::profiles::names(), current: crate::profiles::current(), name: String::new() }; ui.close(); }
            if item(ui, Icon::Info, t("Commands and shortcuts"), p.text).clicked() { self.dialog = Dialog::Help; ui.close(); }
        });
        ui.add_space(6.0);
        if spot(ui, t("Home"), self.space.is_none(), |ui, rect| { ui.painter().rect_filled(rect, 8, p.raised); icon::paint(ui.painter(), icon::within(rect, 20.0), Icon::Home, p.text); }).clicked() { self.space = None; }
        let loud: std::collections::HashSet<&str> = state.rooms.iter().filter(|r| !r.muted && (r.unread > 0 || r.marked_unread)).map(|r| r.id.as_str()).collect();
        ScrollArea::vertical().max_height((ui.available_height() - 48.0).max(40.0)).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            for space in state.rooms.iter().filter(|r| r.is_space && r.membership == Membership::Joined) {
                let response = spot(ui, &space.name, self.space.as_ref() == Some(&space.id), |ui, rect| paint_face(ui, rect, 8.0, &space.id, &space.name, space.avatar.as_deref(), pics));
                let below = state.space_children.get(&space.id).map_or(&[][..], Vec::as_slice);
                if below.iter().any(|id| loud.contains(id.as_str())) {
                    let at = response.rect.right_top() + vec2(-4.0, 5.0);
                    ui.painter().circle_filled(at, 6.0, p.rail);
                    ui.painter().circle_filled(at, 4.0, p.accent);
                }
                if response.clicked() { self.space = Some(space.id.clone()); }
                response.context_menu(|ui| self.space_menu(ui, space, state, out));
            }
            if spot(ui, t("New space"), false, |ui, rect| { ui.painter().rect_filled(rect, 8, p.raised); icon::paint(ui.painter(), icon::within(rect, 18.0), Icon::Plus, p.muted); }).clicked() {
                self.dialog = Dialog::NewRoom { name: String::new(), topic: String::new(), encrypted: false, public: false, space: true, video: false };
            }
        });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| if icon_button(ui, Icon::Settings, t("Settings"), 40.0).clicked() { self.show_settings(preferences::Page::open(state), out); });
    }

    fn space_menu(&mut self, ui: &mut Ui, space: &RoomRow, state: &State, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        if item(ui, Icon::Explore, t("Rooms in this space"), p.text).clicked() { self.dialog = Dialog::Space(space.id.clone()); out.push(Command::Room { room: space.id.clone(), action: crate::backend::rooms::Action::BrowseSpace }); ui.close(); }
        if item(ui, Icon::Person, t("Invite"), p.text).clicked() { self.dialog = Dialog::Invite { room: space.id.clone(), who: String::new() }; ui.close(); }
        if item(ui, Icon::Settings, t("Space settings"), p.text).clicked() { self.room_settings(space, state, room::Tab::General, out); ui.close(); }
        if item(ui, Icon::Leave, t("Leave"), p.alert).clicked() { self.dialog = Dialog::Leave(space.id.clone()); ui.close(); }
    }

    fn rooms(&mut self, ui: &mut Ui, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        ui.spacing_mut().item_spacing.y = 0.0;
        let browse = Dialog::Directory { query: String::new(), server: String::new() };
        let find = Panel::top("room-search-row").exact_size(64.0).frame(Frame::new().inner_margin(Margin::symmetric(12, 0))).show(ui, |ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, Icon::Explore, t("Browse public rooms"), 36.0).clicked() { self.dialog = browse; out.push(Command::Browse { query: String::new(), server: String::new() }); }
            search_field(ui, &mut self.search, t("Find a conversation"), Some(egui::Id::unique("room-search")))
        }).inner).inner;
        let space = self.space.as_ref().and_then(|id| state.rooms.iter().find(|r| r.id == *id));
        Frame::new().inner_margin(Margin { left: 16, right: 12, top: 10, bottom: 8 }).show(ui, |ui| ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let new = icon_button(ui, Icon::Compose, t("New"), 32.0);
            egui::Popup::menu(&new).show(|ui| {
                if item(ui, Icon::Chat, t("Direct message"), p.text).clicked() { self.dialog = Dialog::Direct(String::new()); ui.close(); }
                if item(ui, Icon::People, t("Room"), p.text).clicked() { self.dialog = Dialog::NewRoom { name: String::new(), topic: String::new(), encrypted: true, public: false, space: false, video: false }; ui.close(); }
                if item(ui, Icon::Grid, t("Space"), p.text).clicked() { self.dialog = Dialog::NewRoom { name: String::new(), topic: String::new(), encrypted: false, public: false, space: true, video: false }; ui.close(); }
                if item(ui, Icon::Link, t("Join by address"), p.text).clicked() { self.dialog = Dialog::Join(String::new()); ui.close(); }
            });
            let order = icon_button(ui, Icon::Sort, t("Order and sections"), 32.0);
            egui::Popup::menu(&order).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                use crate::{backend::common::Action, settings::Order};
                let mut settings = state.settings.clone();
                ui.label(RichText::new(t("Sort by")).small().color(p.muted));
                for (order, label) in [(Order::Activity, t("Activity")), (Order::Unread, t("Unread first")), (Order::Alphabet, t("A to Z"))] { ui.radio_value(&mut settings.order, order, label); }
                ui.add_enabled(!settings.compact, egui::Checkbox::new(&mut settings.last_messages, t("Show the last message below each conversation")));
                ui.checkbox(&mut settings.home_all, t("Show all rooms in Home")).on_hover_text(t("Otherwise rooms of your spaces are only listed there."));
                if settings != state.settings { out.push(Command::Configure(settings)); }
                ui.separator();
                let sections = &state.common.sections;
                let (mut shown, mut people) = (sections.shown, sections.people);
                if ui.checkbox(&mut shown, t("Show sections")).changed() { out.push(Command::Common(Action::ShowSections(shown))); }
                if ui.add_enabled(shown, egui::Checkbox::new(&mut people, t("People in their own section"))).changed() { out.push(Command::Common(Action::ShowPeople(people))); }
                if shown && item(ui, Icon::Plus, t("New section…"), p.text).clicked() { self.dialog = Dialog::Section { tag: None, name: String::new(), room: None }; ui.close(); }
            });
            if let Some(space) = space {
                let more = icon_button(ui, Icon::Down, t("Space"), 32.0);
                egui::Popup::menu(&more).show(|ui| self.space_menu(ui, space, state, out));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(space.map_or(t("Home"), |r| &r.name)).size(20.0).family(theme::bold_family())).truncate()));
        })));
        let invited = self.filter == Filter::Invites || state.rooms.iter().any(|r| r.membership == Membership::Invited);
        Frame::new().inner_margin(Margin { left: 12, right: 12, top: 0, bottom: 12 }).show(ui, |ui| ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5.0, 6.0);
            for (f, label) in [(Filter::Unread, t("Unread")), (Filter::People, t("People")), (Filter::Rooms, t("Rooms")), (Filter::Favourites, t("Favourites")), (Filter::Invites, t("Invites"))] {
                if f == Filter::Invites && !invited { continue; }
                let on = self.filter == f;
                let (fill, color, edge) = if on { (p.text, p.page, p.text) } else { (p.side, p.text, p.border) };
                let chip = egui::Button::new(RichText::new(label).family(egui::FontFamily::Proportional).size(13.0).color(color)).small().selected(on).fill(fill).stroke(Stroke::new(1.0, edge)).min_size(vec2(0.0, 28.0));
                if ui.add(chip).clicked() { self.filter = if on { Filter::All } else { f }; }
            }
        }));
        let shown = visible(state, self.space.as_deref(), &self.search, self.filter);
        // Enter opens the first match.
        if find.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && let Some(room) = shown.first() { self.search.clear(); self.open(room.id.clone(), out); return; }
        let small = state.settings.compact;
        // One line for each then, with the usual pictures.
        let brief = small || !state.settings.last_messages;
        let height = if small { 40.0 } else if brief { 44.0 } else { 52.0 };
        let plain = self.filter != Filter::All || !self.search.trim().is_empty();
        let lines: Vec<Entry> = if plain { shown.into_iter().map(Entry::Room).collect() } else { grouped(state, shown) };
        let tall = |entry: &Entry| if let Entry::Room(_) = entry { height } else { 36.0 };
        ScrollArea::vertical().auto_shrink(false).show_viewport(ui, |ui, view| { let mut below = 0.0; for entry in &lines {
            let top = below;
            below += tall(entry);
            // Only what can be seen is worth the work.
            if below < view.top() || top > view.bottom() { ui.add_space(tall(entry)); continue; }
            let room = match *entry { Entry::Room(room) => room, Entry::Heading { tag, rooms, unread } => { self.heading(ui, tag, rooms, unread, state, out); continue; } };
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &room.name));
            let (open, over) = (state.timeline.room == room.id, ui.rect_contains_pointer(rect));
            let inside = rect.shrink2(vec2(12.0, if small { 2.0 } else { 4.0 }));
            if open {
                ui.painter().rect_filled(inside, 8, p.raised);
                ui.painter().rect_filled(Rect::from_min_max(egui::pos2(rect.left(), inside.top() + 5.0), egui::pos2(rect.left() + 4.0, inside.bottom() - 5.0)), CornerRadius { nw: 0, sw: 0, ne: 4, se: 4 }, p.accent);
            } else if over || response.has_focus() { ui.painter().rect_filled(inside, 8, p.hover); }
            let side = if small { 24.0 } else { 32.0 };
            let face = Rect::from_center_size(inside.left_center() + vec2(8.0 + side / 2.0, 0.0), vec2(side, side));
            paint_avatar(ui, face, &room.id, &room.name, state.face(room), pics);
            if let Some(presence) = room.partner.as_ref().and_then(|u| state.presence.get(u)) { dot(ui, face, presence, if open { p.raised } else if over { p.hover } else { p.side }); }
            // What is new stands at the end of the row, until the pointer is there to open the menu.
            let mut end = inside.right() - 8.0;
            let more = over.then(|| {
                let spot = Rect::from_center_size(egui::pos2(end - 10.0, rect.center().y), vec2(28.0, 28.0));
                let more = ui.interact(spot, response.id.with("more"), Sense::click());
                more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("More")));
                icon::paint(ui.painter(), icon::within(spot, 20.0), Icon::More, if more.hovered() { p.text } else { p.muted });
                more
            });
            let unread = room.unread > 0 || room.marked_unread || room.membership == Membership::Invited;
            if more.is_some() { end -= 28.0; } else {
                if unread && room.unread == 0 && room.mentions == 0 && room.membership != Membership::Invited { ui.painter().circle_filled(egui::pos2(end - 5.0, rect.center().y), 4.0, p.accent); end -= 14.0; }
                else if unread {
                    let count = if room.mentions > 0 { room.mentions } else { room.unread.max(1) };
                    let text = ui.painter().layout_no_wrap(if count > 99 { "99+".into() } else { count.to_string() }, FontId::new(11.0, theme::bold_family()), if room.muted { p.page } else { p.on_accent });
                    let badge = Rect::from_center_size(egui::pos2(end - (text.size().x + 10.0).max(18.0) / 2.0, rect.center().y), vec2((text.size().x + 10.0).max(18.0), 18.0));
                    ui.painter().rect_filled(badge, 9, if room.muted { p.muted } else { p.accent });
                    ui.painter().galley(badge.center() - text.size() / 2.0, text, p.on_accent);
                    end = badge.left() - 4.0;
                    if room.mentions > 0 { ui.painter().text(egui::pos2(end - 7.0, rect.center().y), Align2::CENTER_CENTER, "@", FontId::new(14.0, theme::bold_family()), p.accent); end -= 18.0; }
                }
                if !room.in_call.is_empty() { icon::paint(ui.painter(), Rect::from_center_size(egui::pos2(end - 8.0, rect.center().y), vec2(17.0, 17.0)), Icon::Video, p.accent); end -= 22.0; }
                else if room.muted { icon::paint(ui.painter(), Rect::from_center_size(egui::pos2(end - 8.0, rect.center().y), vec2(17.0, 17.0)), Icon::BellOff, p.muted); end -= 22.0; }
            }
            let left = face.right() + 12.0;
            let below = if brief { String::new() } else if room.in_call.is_empty() { bidi::line(&room.preview).into_owned() } else { tf("In call: {}", &[&room.in_call.len().to_string()]) };
            let font = FontId::new(15.0, if unread { theme::bold_family() } else { egui::FontFamily::Proportional });
            let middle = rect.center().y;
            let good = room.partner.as_ref().is_some_and(|u| state.trusted.contains(u));
            let high = if below.is_empty() { middle } else { middle - 9.0 };
            let wide = line(ui, egui::pos2(left, high), end - left - if good { 22.0 } else { 4.0 }, &bidi::line(&room.name), font, p.text);
            if good { icon::badge(ui.painter(), Rect::from_center_size(egui::pos2(left + wide + 11.0, high), vec2(14.0, 14.0)), p.good, p.side); }
            if !below.is_empty() { line(ui, egui::pos2(left, middle + 11.0), end - left - 4.0, &below, FontId::proportional(13.0), if room.in_call.is_empty() { p.muted } else { p.accent }); }
            if response.clicked() { self.open(room.id.clone(), out); }
            let asked = response.secondary_clicked() || more.is_some_and(|m| m.clicked());
            egui::Popup::menu(&response).open_memory(asked.then_some(egui::SetOpenCommand::Bool(true))).at_pointer_fixed().show(|ui| {
                let id = room.id.clone();
                for (icon, label, command) in [
                    (Icon::Chat, if room.marked_unread { t("Clear unread mark") } else { t("Mark as unread") }, Command::MarkUnread { room: id.clone(), on: !room.marked_unread }),
                    (Icon::Star, if room.favourite { t("Remove from favourites") } else { t("Add to favourites") }, Command::Favourite { room: id.clone(), on: !room.favourite }),
                    (Icon::Down, if room.low_priority { t("Normal priority") } else { t("Low priority") }, Command::LowPriority { room: id.clone(), on: !room.low_priority }),
                    (Icon::Link, t("Copy link"), Command::Room { room: id.clone(), action: crate::backend::rooms::Action::CopyLink }),
                ] { if item(ui, icon, label, p.text).clicked() { out.push(command); ui.close(); } }
                let notify = egui::containers::menu::SubMenuButton::from_button(egui::Button::new(t("Notify me about")).right_text("⏵").with_class(theme::ICON));
                let (notify, _) = notify.ui(ui, |ui| for (level, label) in room::levels() { if ui.radio(room.notify == Some(level), label).clicked() { out.push(Command::SetNotify { room: id.clone(), level }); ui.close(); } });
                icon::paint(ui.painter(), icon::before(notify.rect), Icon::Bell, p.muted);
                if state.common.sections.shown && room.membership == Membership::Joined {
                    use crate::backend::common::Action;
                    let now = state.tags.get(&id);
                    let into = egui::containers::menu::SubMenuButton::from_button(egui::Button::new(t("Move to section")).right_text("⏵").with_class(theme::ICON));
                    let (into, _) = into.ui(ui, |ui| {
                        for s in &state.common.sections.known { if ui.radio(now == Some(&s.tag), &s.name).clicked() { out.push(Command::Common(Action::PutInSection { room: id.clone(), tag: Some(s.tag.clone()) })); ui.close(); } }
                        if now.is_some() && ui.button(t("Take out of its section")).clicked() { out.push(Command::Common(Action::PutInSection { room: id.clone(), tag: None })); ui.close(); }
                        if ui.button(t("New section…")).clicked() { self.dialog = Dialog::Section { tag: None, name: String::new(), room: Some(id.clone()) }; ui.close(); }
                    });
                    icon::paint(ui.painter(), icon::before(into.rect), Icon::Grid, p.muted);
                }
                if item(ui, Icon::Settings, t("Room settings"), p.text).clicked() { self.room_settings(room, state, room::Tab::General, out); ui.close(); }
                if item(ui, Icon::Leave, t("Leave"), p.alert).clicked() { self.dialog = Dialog::Leave(id); ui.close(); }
            });
        } });
    }

    /// The name of a section, which opens and closes it.
    fn heading(&mut self, ui: &mut Ui, tag: &str, rooms: usize, unread: usize, state: &State, out: &mut Vec<Command>) {
        use crate::backend::common::Action;
        let p = palette(ui.ctx());
        let own = state.common.sections.known.iter().find(|s| s.tag == tag);
        let name = match tag { INVITED => t("Invites"), FAVOURITES => t("Favourites"), LATER => t("Low priority"), Sections::PEOPLE => t("People"), Sections::CHATS => t("Chats"), _ => own.map_or("", |s| &s.name) };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
        let closed = state.settings.closed.contains(tag);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tf(if closed { "Open section {}" } else { "Close section {}" }, &[name])));
        if response.hovered() || response.has_focus() { ui.painter().rect_filled(rect.shrink2(vec2(12.0, 3.0)), 8, p.hover); }
        let arrow = Rect::from_center_size(egui::pos2(rect.left() + 27.0, rect.center().y), vec2(16.0, 16.0));
        icon::paint(ui.painter(), arrow, if closed { Icon::Right } else { Icon::Down }, p.muted);
        line(ui, egui::pos2(rect.left() + 40.0, rect.center().y), rect.width() - 90.0, &bidi::line(name), FontId::new(13.0, theme::bold_family()), p.muted);
        // Closed ones still tell that something is new inside.
        let count = if closed && unread > 0 { unread } else { rooms };
        ui.painter().text(egui::pos2(rect.right() - 20.0, rect.center().y), Align2::RIGHT_CENTER, count.to_string(), FontId::proportional(12.0), if closed && unread > 0 { p.accent } else { p.muted });
        if response.clicked() {
            let mut settings = state.settings.clone();
            if !settings.closed.remove(tag) { settings.closed.insert(tag.into()); }
            out.push(Command::Configure(settings));
        }
        if !state.common.sections.order.iter().any(|t| t == tag) { return; }
        response.context_menu(|ui| {
            for (label, down) in [(t("Move up"), false), (t("Move down"), true)] { if ui.button(label).clicked() { out.push(Command::Common(Action::MoveSection { tag: tag.into(), down })); ui.close(); } }
            if let Some(own) = own {
                if item(ui, Icon::Edit, t("Rename"), p.text).clicked() { self.dialog = Dialog::Section { tag: Some(own.tag.clone()), name: own.name.clone(), room: None }; ui.close(); }
                if item(ui, Icon::Trash, t("Remove section"), p.alert).on_hover_text(t("Its rooms stay, under Chats.")).clicked() { out.push(Command::Common(Action::RemoveSection(own.tag.clone()))); ui.close(); }
            }
        });
    }

    fn header(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let joined = room.membership == Membership::Joined;
        // In a small window only the most needed buttons fit next to the name; the room's information leads to the rest.
        let narrow = ui.available_width() < 580.0;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if joined {
                let on = |side: Side| self.side == side && state.thread.is_none();
                let (people, info, threads) = (on(Side::Members), on(Side::Info), on(Side::Threads));
                if !narrow && face_pile(ui, room, state, people, pics).clicked() { self.beside(Side::Members, room, state, out); }
                if icon_toggle(ui, Icon::Info, t("Room info"), 36.0, info).clicked() { self.beside(Side::Info, room, state, out); }
                if !narrow && icon_toggle(ui, Icon::Threads, t("Threads"), 36.0, threads).clicked() { self.beside(Side::Threads, room, state, out); }
                if state.call.is_none() {
                    if !room.in_call.is_empty() { if primary(ui, &tf("Join call ({})", &[&room.in_call.len().to_string()]), 0.0) { out.push(Command::StartCall { room: room.id.clone(), video: false }); } }
                    else {
                        let voice = icon_button(ui, Icon::Voice, t("Voice call"), 36.0);
                        // Two people can also do without a call server.
                        if room.members == 2 { egui::Popup::menu(&voice).show(|ui| {
                            if item(ui, Icon::Voice, t("Group call"), p.text).clicked() { out.push(Command::StartCall { room: room.id.clone(), video: false }); ui.close(); }
                            if item(ui, Icon::Person, t("Direct call"), p.text).on_hover_text(t("Connects the two of you without a call server. Works with older apps.")).clicked() { out.push(Command::StartDirectCall { room: room.id.clone(), video: false }); ui.close(); }
                        }); }
                        else if voice.clicked() { out.push(Command::StartCall { room: room.id.clone(), video: false }); }
                        if icon_button(ui, Icon::Video, t("Video call"), 36.0).clicked() { out.push(Command::StartCall { room: room.id.clone(), video: true }); }
                    }
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let face = avatar(ui, &room.id, &room.name, state.face(room), 40.0, pics);
                let open = !room.encrypted;
                let name = egui::Label::new(RichText::new(bidi::line(&room.name)).size(17.0).family(theme::bold_family())).truncate().sense(Sense::click());
                let partner = room.partner.as_ref();
                let (good, presence) = (partner.is_some_and(|u| state.trusted.contains(u)), partner.and_then(|u| state.presence.get(u)));
                if let Some(presence) = presence { dot(ui, face.rect, presence, p.page); }
                let width = (ui.available_width() - if open { 32.0 } else { 0.0 } - if good { 30.0 } else { 0.0 }).max(20.0);
                let name = ui.scope(|ui| { ui.set_max_width(width); ui.add(name) }).inner.on_hover_cursor(egui::CursorIcon::PointingHand);
                let name = if room.topic.is_empty() { name } else { name.on_hover_text(bidi::line(&room.topic)) };
                if good { trusted(ui, 18.0); }
                if open {
                    let (rect, lock) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    icon::paint(ui.painter(), rect, Icon::LockOff, p.muted);
                    lock.on_hover_text(t("Not encrypted"));
                }
                if let Some(presence) = presence && ui.available_width() > 60.0 {
                    ui.add(egui::Label::new(RichText::new(around(presence)).size(13.0).color(p.muted)).truncate()).on_hover_text(&presence.said);
                }
                if joined && (face.clicked() || name.clicked()) { self.beside(Side::Info, room, state, out); }
            });
        });
    }

    /// The pinned messages above the conversation, one at a time. Each click leads to one and brings up the one before it.
    fn banner(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let pinned: Vec<&Message> = state.pinned.iter().filter_map(|r| match r { Row::Message(m) if m.event_id.as_ref().is_some_and(|id| room.pinned.contains(id)) => Some(&**m), _ => None }).collect();
        let count = pinned.len();
        if self.pin.0 != room.id || self.pin.1 != count { self.pin = (room.id.clone(), count, count.saturating_sub(1)); }
        let Some(m) = pinned.get(self.pin.2) else { return };
        let now = self.pin.2;
        Panel::top("pinned-banner").exact_size(if count > 1 { 60.0 } else { 48.0 }).frame(Frame::new().fill(p.page).inner_margin(Margin { left: 16, right: 12, top: 0, bottom: 0 })).show(ui, |ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if count > 1 {
                let open = self.side == Side::Pinned && state.thread.is_none();
                if ui.button(if open { t("Close list") } else { t("View all") }).clicked() { self.beside(Side::Pinned, room, state, out); }
            }
            let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
            let text = format!("{}: {}", m.sender_name, message::gist(&m.body));
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} {text}", t("Pinned message"))));
            if response.hovered() || response.has_focus() { ui.painter().rect_filled(rect.shrink2(vec2(0.0, 5.0)), 8, p.hover); }
            let mut left = rect.left() + 8.0;
            if count > 1 {
                // Never more than three marks; with more messages they stand for the group that the current one is in.
                let marks = count.min(3);
                let (first, tall) = (now / marks * marks, (rect.height() - 20.0) / marks as f32);
                for i in 0..marks {
                    if first + i >= count { continue; }
                    let top = rect.top() + 10.0 + tall * i as f32;
                    ui.painter().rect_filled(Rect::from_min_size(egui::pos2(left, top), vec2(2.0, tall - 2.0)), 1, if first + i == now { p.accent } else { p.border });
                }
                left += 12.0;
            }
            icon::paint(ui.painter(), Rect::from_center_size(egui::pos2(left + 10.0, rect.center().y), vec2(20.0, 20.0)), Icon::Pin, p.muted);
            left += 30.0;
            let wide = rect.right() - left - 8.0;
            if count > 1 { line(ui, egui::pos2(left, rect.center().y - 10.0), wide, &tf("{} of {} pinned messages", &[&(now + 1).to_string(), &count.to_string()]), FontId::new(13.0, theme::bold_family()), p.accent); }
            line(ui, egui::pos2(left, rect.center().y + if count > 1 { 10.0 } else { 0.0 }), wide, &bidi::line(&text), FontId::proportional(14.5), p.text);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && let Some(id) = &m.event_id {
                out.push(Command::OpenAt { room: room.id.clone(), event_id: id.clone() });
                self.pin.2 = now.checked_sub(1).unwrap_or(count - 1);
            }
        }));
    }

    /// Opens something next to the conversation, or closes it if it is there already.
    fn beside(&mut self, side: Side, room: &RoomRow, state: &State, out: &mut Vec<Command>) {
        let same = self.side == side && state.thread.is_none();
        if state.thread.is_some() { out.push(Command::CloseThread); }
        self.side = if same { Side::None } else { side };
        self.looking.focus = true;
        match self.side {
            Side::Polls => out.push(Command::Room { room: room.id.clone(), action: crate::backend::rooms::Action::Polls }),
            Side::Threads => out.push(Command::Room { room: room.id.clone(), action: crate::backend::rooms::Action::Threads }),
            _ => {}
        }
    }
}

/// An entry of the rail, with an outline around the one that is open.
fn spot(ui: &mut Ui, label: &str, open: bool, draw: impl FnOnce(&mut Ui, Rect)) -> egui::Response {
    let p = palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if open { ui.painter().rect_stroke(rect, 12, Stroke::new(3.0, p.text), egui::StrokeKind::Inside); }
    else if response.hovered() || response.has_focus() { ui.painter().rect_filled(rect, 12, p.raised); }
    draw(ui, rect.shrink(if open { 5.0 } else { 4.0 }));
    response.on_hover_text(label)
}

/// Turns while something is awaited. Unlike egui's own it doesn't ask for as many pictures as the screen can show.
fn spinner(ui: &mut Ui) -> egui::Response {
    let side = ui.style().spacing.interact_size.y;
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::new(egui::Role::ProgressIndicator));
    if ui.is_rect_visible(rect) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        let from = ui.input(|i| i.time) as f32 * 5.0 % std::f32::consts::TAU;
        let points = (0..=20).map(|i| rect.center() + egui::Vec2::angled(from + i as f32 * 0.21) * (side / 2.0 - 4.0)).collect();
        ui.painter().add(egui::Shape::line(points, Stroke::new(2.5, palette(ui.ctx()).muted)));
    }
    response
}

/// A round button that only shows an icon. Screen readers get its label, and so does who rests the pointer on it.
fn icon_button(ui: &mut Ui, icon: Icon, label: &str, size: f32) -> egui::Response { icon_toggle(ui, icon, label, size, false) }

fn icon_toggle(ui: &mut Ui, icon: Icon, label: &str, size: f32, on: bool) -> egui::Response { let p = palette(ui.ctx()); icon_colored(ui, icon, label, size, on, p.muted, p.text) }

fn icon_colored(ui: &mut Ui, icon: Icon, label: &str, size: f32, on: bool, usual: Color32, touched: Color32) -> egui::Response {
    let p = palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| if on { egui::WidgetInfo::selected(egui::Role::Button, enabled, true, label) } else { egui::WidgetInfo::labeled(egui::Role::Button, enabled, label) });
    let over = response.hovered() || response.has_focus();
    if over || on { ui.painter().circle_filled(rect.center(), size / 2.0, if on { p.tint } else { p.raised }); }
    icon::paint(ui.painter(), icon::within(rect, (size * 0.6).min(24.0)), icon, if on { p.accent } else if over { touched } else { usual });
    response.on_hover_text(label)
}

/// A row of a menu or list, with an icon in front.
fn item(ui: &mut Ui, icon: Icon, label: &str, color: Color32) -> egui::Response {
    let button = egui::Button::new(RichText::new(label).family(egui::FontFamily::Proportional).color(color)).frame_when_inactive(false).with_class(theme::ROW).with_class(theme::ICON);
    let response = ui.add(button);
    icon::paint(ui.painter(), icon::before(response.rect), icon, if color == palette(ui.ctx()).text { palette(ui.ctx()).muted } else { color });
    response
}

/// Whether someone is around, at the edge of their picture.
fn dot(ui: &Ui, face: Rect, presence: &Presence, back: Color32) {
    let p = palette(ui.ctx());
    let r = (face.width() * 0.13).clamp(3.5, 6.5);
    let at = face.right_bottom() - vec2(r, r);
    ui.painter().circle_filled(at, r + 2.0, back);
    match presence.state {
        Around::Online => { ui.painter().circle_filled(at, r, p.good); }
        // Not only told apart by the colour.
        Around::Away => { ui.painter().circle_stroke(at, r - 0.75, Stroke::new(1.5, p.good)); ui.painter().circle_filled(at, r * 0.35, p.good); }
        Around::Offline => { ui.painter().circle_stroke(at, r - 0.75, Stroke::new(1.5, p.muted)); }
    }
}

/// The same in words.
fn around(presence: &Presence) -> String {
    match presence.state {
        Around::Online => t("Online").into(),
        Around::Away => t("Away").into(),
        Around::Offline if presence.seen_ms > 0 => tf("Last seen: {}", &[&when(presence.seen_ms)]),
        Around::Offline => t("Offline").into(),
    }
}

/// Says that somebody's keys were compared.
fn trusted(ui: &mut Ui, size: f32) {
    let p = palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, t("Verified person")));
    icon::badge(ui.painter(), rect, p.good, p.page);
    response.on_hover_text(t("You verified this person's keys."));
}

/// How long something took.
fn lasted(ms: u64) -> String {
    let s = ms / 1_000;
    match (s / 3_600, s / 60 % 60, s % 60) { (0, 0, s) => format!("{s}s"), (0, m, s) => format!("{m}m {s}s"), (h, m, s) => format!("{h}h {m}m {s}s") }
}

/// A page of a dialog, in the list at its side.
fn tab(ui: &mut Ui, icon: Icon, label: &str, open: bool) -> bool {
    let button = egui::Button::selectable(open, RichText::new(label).family(egui::FontFamily::Proportional)).min_size(vec2(200.0, 40.0)).with_class(theme::TAB).with_class(theme::ICON);
    let response = ui.add(button);
    let p = palette(ui.ctx());
    icon::paint(ui.painter(), icon::before(response.rect), icon, if open { p.text } else { p.muted });
    response.clicked()
}

/// A round field with a magnifying glass.
fn search_field(ui: &mut Ui, text: &mut String, hint: &str, id: Option<egui::Id>) -> egui::Response {
    let p = palette(ui.ctx());
    let mut field = TextEdit::singleline(text).hint_text(hint).desired_width(f32::INFINITY).frame(Frame::new().fill(p.page).stroke(Stroke::new(1.0, p.border)).corner_radius(18).inner_margin(Margin { left: 38, right: 12, top: 8, bottom: 8 }));
    if let Some(id) = id { field = field.id(id); }
    let response = ui.add(field);
    icon::paint(ui.painter(), Rect::from_center_size(response.rect.left_center() + vec2(21.0, 0.0), vec2(20.0, 20.0)), Icon::Search, p.muted);
    response
}

/// The first few people of the room and how many there are.
fn face_pile(ui: &mut Ui, room: &RoomRow, state: &State, on: bool, pics: &mut Pictures) -> egui::Response {
    let p = palette(ui.ctx());
    let faces: Vec<&MemberRow> = state.members.iter().filter(|m| !m.invited).take(3).collect();
    let color = if on { p.accent } else { p.muted };
    let count = ui.painter().layout_no_wrap(room.members.to_string(), FontId::new(13.0, theme::bold_family()), color);
    let pile = if faces.is_empty() { 0.0 } else { 20.0 + 14.0 * (faces.len() - 1) as f32 };
    let (rect, response) = ui.allocate_exact_size(vec2(pile + count.size().x + 22.0, 32.0), Sense::click());
    let label = format!("{} {}", t("People"), room.members);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let fill = if on { p.tint } else if response.hovered() || response.has_focus() { p.raised } else { p.page };
    ui.painter().rect_filled(rect, 16, fill);
    for (i, m) in faces.iter().enumerate() {
        let at = egui::pos2(rect.left() + 17.0 + 14.0 * i as f32, rect.center().y);
        ui.painter().circle_filled(at, 11.5, fill);
        paint_avatar(ui, Rect::from_center_size(at, vec2(20.0, 20.0)), &m.user_id, &m.name, m.avatar.as_deref(), pics);
    }
    ui.painter().galley(egui::pos2(rect.right() - 8.0 - count.size().x, rect.center().y - count.size().y / 2.0), count, color);
    response.on_hover_text(label)
}

/// Something next to the conversation, or in its place.
fn aside(ui: &mut Ui, alone: bool, panel: Panel, frame: Frame, add: impl FnOnce(&mut Ui)) {
    if alone { CentralPanel::default().frame(frame).show(ui, add); } else { panel.frame(frame).show(ui, add); }
}

const INVITED: &str = "invited";
const FAVOURITES: &str = "favourites";
const LATER: &str = "later";

/// The sections of the list from top to bottom, as far as they are wanted.
fn sections(state: &State) -> Vec<&str> {
    let sections = &state.common.sections;
    let own = sections.order.iter().map(String::as_str).filter(|tag| if sections.shown { sections.people || *tag != Sections::PEOPLE } else { *tag == Sections::CHATS });
    [INVITED, FAVOURITES].into_iter().chain(own).chain([LATER]).collect()
}

fn section<'a>(state: &'a State, room: &RoomRow, all: &[&'a str]) -> usize {
    let tag = if room.membership == Membership::Invited { INVITED } else if room.favourite { FAVOURITES } else if room.low_priority { LATER }
        else if let Some(tag) = state.tags.get(&room.id).filter(|tag| all.contains(&tag.as_str())) { tag }
        else if room.direct && all.contains(&Sections::PEOPLE) { Sections::PEOPLE } else { Sections::CHATS };
    all.iter().position(|t| *t == tag).unwrap_or(0)
}

fn visible<'a>(state: &'a State, space: Option<&str>, search: &str, filter: Filter) -> Vec<&'a RoomRow> {
    use crate::settings::Order;
    let search = search.trim().to_lowercase();
    let children: Option<std::collections::HashSet<&String>> = space.map(|id| state.space_children.get(id).into_iter().flatten().collect());
    let elsewhere: std::collections::HashSet<&String> = if state.settings.home_all { Default::default() } else { state.space_children.values().flatten().collect() };
    let mut rooms: Vec<_> = state.rooms.iter().filter(|r| {
        (!r.is_space || r.membership == Membership::Invited)
            && children.as_ref().is_none_or(|c| c.contains(&r.id))
            && (space.is_some() || state.settings.home_all || r.direct || r.favourite || !elsewhere.contains(&r.id))
            && !(r.membership == Membership::Invited && r.inviter.as_ref().is_some_and(|i| state.common.banned.iter().any(|b| b.hides(i))))
            && (search.is_empty() || r.name.to_lowercase().contains(&search))
            && match filter {
                Filter::All => true,
                Filter::Unread => r.unread > 0 || r.marked_unread,
                Filter::People => r.direct,
                Filter::Rooms => !r.direct,
                Filter::Favourites => r.favourite,
                Filter::Invites => r.membership == Membership::Invited,
            }
    }).collect();
    let all = sections(state);
    // Stable, so rooms stay in order of recency inside each group.
    match state.settings.order {
        Order::Activity => rooms.sort_by_key(|r| section(state, r, &all)),
        Order::Alphabet => rooms.sort_by_cached_key(|r| (section(state, r, &all), r.name.to_lowercase())),
        Order::Unread => rooms.sort_by_key(|r| (section(state, r, &all), if !r.in_call.is_empty() { 0 } else if r.mentions > 0 { 1 } else if r.muted { 5 } else if r.unread > 0 { 2 } else if r.marked_unread { 3 } else { 4 })),
    }
    rooms
}

/// A line of the room list.
#[derive(Clone, Copy)]
enum Entry<'a> { Heading { tag: &'a str, rooms: usize, unread: usize }, Room(&'a RoomRow) }

/// Puts a heading above each section, unless there is only one.
fn grouped<'a>(state: &'a State, rooms: Vec<&'a RoomRow>) -> Vec<Entry<'a>> {
    let all = sections(state);
    let mut groups: Vec<Vec<&RoomRow>> = vec![Vec::new(); all.len()];
    for room in rooms { groups[section(state, room, &all)].push(room); }
    let own = |tag: &str| state.common.sections.known.iter().any(|s| s.tag == tag);
    if !state.common.sections.shown || all.iter().zip(&groups).all(|(tag, g)| *tag == Sections::CHATS || (g.is_empty() && !own(tag))) { return groups.into_iter().flatten().map(Entry::Room).collect(); }
    let mut out = Vec::new();
    for (tag, group) in all.into_iter().zip(groups) {
        if group.is_empty() && !own(tag) { continue; }
        out.push(Entry::Heading { tag, rooms: group.len(), unread: group.iter().filter(|r| !r.muted && (r.unread > 0 || r.marked_unread || r.membership == Membership::Invited)).count() });
        if !state.settings.closed.contains(tag) { out.extend(group.into_iter().map(Entry::Room)); }
    }
    out
}

/// The button for what most people want to do here.
fn primary(ui: &mut Ui, label: &str, width: f32) -> bool {
    let p = palette(ui.ctx());
    ui.add(egui::Button::new(RichText::new(label).color(p.page).family(theme::bold_family())).fill(p.text).stroke(Stroke::new(1.0, p.text)).min_size(vec2(width, 36.0))).clicked()
}

/// The Tessera mark: a T laid from small tiles.
fn mark(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    ui.painter().rect_filled(rect, size * 0.23, theme::MARK[0]);
    for (x, y, light) in theme::TILES_OF_MARK {
        ui.painter().rect_filled(Rect::from_min_size(rect.min + vec2(x, y) * size, vec2(theme::MARK_TILE, theme::MARK_TILE) * size), size * 0.045, theme::MARK[if light { 2 } else { 1 }]);
    }
}

fn avatar(ui: &mut Ui, id: &str, name: &str, picture: Option<&str>, size: f32, pics: &mut Pictures) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    if ui.is_rect_visible(rect) { paint_avatar(ui, rect, id, name, picture, pics); }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name));
    response
}

fn paint_avatar(ui: &Ui, rect: Rect, id: &str, name: &str, picture: Option<&str>, pics: &mut Pictures) { paint_face(ui, rect, rect.width() / 2.0, id, name, picture, pics); }

/// People and rooms are round, spaces have corners.
fn paint_face(ui: &Ui, rect: Rect, radius: f32, id: &str, name: &str, picture: Option<&str>, pics: &mut Pictures) {
    if let Some(texture) = picture.and_then(|source| pics.get(ui.ctx(), source, 128)) {
        egui::Image::new(&texture).corner_radius(radius).paint_at(ui, rect);
        return;
    }
    let (fill, letter) = theme::tile(id, ui.visuals().dark_mode);
    ui.painter().rect_filled(rect, radius, fill);
    let initial = name.trim_start_matches(['@', '#', '!']).chars().next().unwrap_or('?').to_uppercase().to_string();
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, initial, FontId::new(rect.width() * 0.5, theme::bold_family()), letter);
}

/// Returns whether it took over the dialog layer.
fn verification(ui: &mut Ui, state: &State, out: &mut Vec<Command>) -> bool {
    let p = palette(ui.ctx());
    if state.verify.is_none() && state.new_recovery_key.is_none() { return false; }
    modal(ui, "verification").show(ui.ctx(), |ui| {
        ui.set_width(400.0);
        if let Some(key) = &state.new_recovery_key {
            ui.heading(t("Save your recovery key"));
            ui.label(t("It unlocks your messages if you lose every session. It won't be shown again, so keep it somewhere safe."));
            Frame::new().fill(p.raised).corner_radius(8).inner_margin(Margin::same(12)).show(ui, |ui| ui.add(egui::Label::new(RichText::new(key).monospace()).selectable(true).wrap()));
            ui.horizontal(|ui| {
                if ui.button(t("Copy")).clicked() { ui.ctx().copy_text(key.clone()); }
                if primary(ui, t("I've saved it"), 120.0) { out.push(Command::DismissRecoveryKey); }
            });
            return;
        }
        let Some(v) = &state.verify else { return };
        ui.heading(t("Verification"));
        match &v.stage {
            Stage::Asked => {
                ui.label(tf("{} wants to verify with you.", &[&v.who]));
                if primary(ui, t("Start"), 120.0) { out.push(Command::AcceptVerification); }
            }
            Stage::Waiting => { ui.horizontal(|ui| { spinner(ui); ui.label(tf("Waiting for {}…", &[&v.who])); }); }
            Stage::Show(code) => {
                ui.label(t("Scan this with the other device, if it has a camera."));
                ui.vertical_centered(|ui| scan(ui, code));
                if ui.button(t("Compare pictures instead")).clicked() { out.push(Command::CompareInstead); }
            }
            Stage::Scanned => {
                ui.label(t("The other device has scanned the code. Does it say that everything is all right?"));
                ui.horizontal(|ui| {
                    if primary(ui, t("Yes"), 120.0) { out.push(Command::CompareResult(true)); }
                    if ui.button(RichText::new(t("No")).color(p.alert)).clicked() { out.push(Command::CompareResult(false)); }
                });
            }
            Stage::Compare(items) => {
                ui.label(t("Check that the other screen shows the same, in the same order."));
                ui.horizontal_wrapped(|ui| for (symbol, name) in items { ui.allocate_ui(vec2(86.0, 64.0), |ui| ui.vertical_centered(|ui| { ui.label(RichText::new(symbol).size(28.0)); ui.label(RichText::new(name).small().color(p.muted)); })); });
                ui.horizontal(|ui| {
                    if primary(ui, t("They match"), 120.0) { out.push(Command::CompareResult(true)); }
                    if ui.button(RichText::new(t("They're different")).color(p.alert)).clicked() { out.push(Command::CompareResult(false)); }
                });
            }
            Stage::Done => { ui.colored_label(p.good, tf("Verified with {}.", &[&v.who])); }
            Stage::Cancelled(why) => { ui.label(tf("Verification stopped: {}", &[why])); }
        }
        if ui.button(if matches!(v.stage, Stage::Done | Stage::Cancelled(_)) { t("Close") } else { t("Cancel") }).clicked() { out.push(Command::CloseVerification); }
    });
    true
}

/// A code to scan. It is dark on white in both looks, as many scanners need that.
fn scan(ui: &mut Ui, code: &Code) {
    let dot = (240.0 / (code.width + 8) as f32).floor().max(2.0);
    let side = dot * (code.width + 8) as f32;
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, t("Code to scan")));
    let mut mesh = egui::Mesh::default();
    mesh.add_colored_rect(rect, Color32::WHITE);
    for (i, _) in code.dark.iter().enumerate().filter(|d| *d.1) {
        let at = rect.min + vec2((i % code.width + 4) as f32, (i / code.width + 4) as f32) * dot;
        mesh.add_colored_rect(Rect::from_min_size(at, vec2(dot, dot)), Color32::BLACK);
    }
    ui.painter().add(mesh);
}

/// Signing in on one device with the help of another. The code is shown here in either case.
fn linking(ui: &mut Ui, link: &Link, here: bool, digits: &mut String, out: &mut Vec<Command>) {
    let p = palette(ui.ctx());
    modal(ui, "linking").show(ui.ctx(), |ui| {
        ui.set_width(400.0);
        ui.heading(if here { t("Sign in with a code") } else { t("Sign in on another device") });
        match link {
            Link::Working => { ui.horizontal(|ui| { spinner(ui); ui.label(t("One moment…")); }); }
            Link::Show(code) => {
                ui.label(if here { t("On your phone, open the app's settings, choose to link a new device and scan this.") } else { t("On the new device, choose to sign in with a code and scan this.") });
                ui.vertical_centered(|ui| scan(ui, code));
            }
            Link::Digits => {
                ui.label(t("Type the two digits that the other device shows. This makes sure that nobody is in between."));
                let field = ui.add(TextEdit::singleline(digits).char_limit(2).desired_width(80.0).margin(Margin::symmetric(10, 8)));
                if ui.memory(|m| m.focused().is_none()) { field.request_focus(); }
                let number = (digits.chars().count() == 2).then(|| digits.parse::<u8>().ok()).flatten();
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let go = ui.add_enabled_ui(number.is_some(), |ui| primary(ui, t("Continue"), 120.0)).inner;
                if let Some(number) = number.filter(|_| go || enter) { digits.clear(); out.push(Command::LinkDigits(number)); }
            }
            Link::Browser(letters) => {
                ui.horizontal(|ui| { spinner(ui); ui.label(if here { t("Allow the sign-in on the other device.") } else { t("Allow the sign-in on the page that just opened.") }); });
                if !letters.is_empty() { ui.label(RichText::new(letters).monospace().size(24.0)); }
                // Servers no longer put the letters into the address, so that nobody approves a stranger by accident.
                ui.label(RichText::new(if here { t("If a page there asks for a code, type these letters.") } else { t("If the page asks for a code, type the letters that the other device shows.") }).small().color(p.muted));
            }
            Link::Done => { ui.colored_label(p.good, t("The other device is signed in and has your message keys.")); }
        }
        if ui.button(if *link == Link::Done { t("Close") } else { t("Cancel") }).clicked() { digits.clear(); out.push(if here { Command::CancelSignIn } else { Command::CloseLink }); }
    });
}

/// One line of text with its middle at this height, cut off where it gets too long.
/// Returns how wide it became.
fn line(ui: &Ui, at: egui::Pos2, width: f32, text: &str, font: FontId, color: Color32) -> f32 {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    let galley = ui.painter().layout_job(job);
    let wide = galley.size().x;
    ui.painter().galley(at - vec2(0.0, galley.size().y / 2.0), galley, color);
    wide
}

/// A line across the conversation with words in the middle.
fn divider(ui: &mut Ui, text: &str, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let galley = ui.painter().layout_no_wrap(text.into(), FontId::new(14.0, theme::bold_family()), color);
    let half = galley.size().x / 2.0 + 16.0;
    let line = Stroke::new(1.0, palette(ui.ctx()).line);
    for range in [rect.left() + 16.0..=rect.center().x - half, rect.center().x + half..=rect.right()] { ui.painter().hline(range, rect.center().y, line); }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
}

/// The name someone goes by in the open room, or their address.
fn named(state: &State, user: &str) -> String { state.members.iter().find(|m| m.user_id == user).map_or_else(|| user.to_owned(), |m| m.name.clone()) }

/// A labelled single line of text.
fn entry(ui: &mut Ui, label: &str, value: &mut String) -> egui::Response {
    let label = ui.label(RichText::new(label).small().color(palette(ui.ctx()).muted));
    ui.add(TextEdit::singleline(value).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8))).labelled_by(label.id)
}

fn secret(ui: &mut Ui, label: &str, value: &mut String) -> egui::Response {
    let label = ui.label(RichText::new(label).small().color(palette(ui.ctx()).muted));
    ui.add(TextEdit::singleline(value).password(true).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8))).labelled_by(label.id)
}

fn local(ms: u64) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    let at = chrono::Utc.timestamp_millis_opt(ms.try_into().ok()?).single()?;
    Some(match *ZONE.read().unwrap() { Some(zone) => at.with_timezone(&zone).fixed_offset(), None => at.with_timezone(&Local).fixed_offset() })
}
fn hours() -> &'static str { if CLOCK_24H.load(Ordering::Relaxed) { "%H:%M" } else { "%-I:%M %p" } }
fn clock(ms: u64) -> String { local(ms).map(|t| t.format(hours()).to_string()).unwrap_or_default() }
fn day(ms: u64) -> String { local(ms).map(|t| t.format_localized("%A, %-d %B %Y", i18n::locale()).to_string()).unwrap_or_default() }
fn when(ms: u64) -> String { local(ms).map(|t| t.format_localized(if Some(t.date_naive()) == local(now_ms()).map(|n| n.date_naive()) { hours() } else { "%-d %b" }, i18n::locale()).to_string()).unwrap_or_default() }
fn size(bytes: u64) -> String { match bytes { 0..1_000 => format!("{bytes} B"), 1_000..1_000_000 => format!("{} kB", bytes / 1_000), _ => format!("{:.1} MB", bytes as f64 / 1e6) } }
fn typing(names: &[String]) -> String { match names { [a] => tf("{} is typing…", &[a]), [a, b] => tf("{} and {} are typing…", &[a, b]), [a, rest @ ..] => tf("{} and {} others are typing…", &[a, &rest.len().to_string()]), [] => String::new() } }

fn modal(ui: &Ui, name: &str) -> egui::Modal { egui::Modal::new(egui::Id::unique(name)).frame(Frame::popup(ui.style()).corner_radius(12).inner_margin(28)) }

#[cfg(test)]
mod tests {
    use super::{*, call::grid, message::vote};

    fn room(name: &str) -> RoomRow { RoomRow { id: format!("!{name}:x"), name: name.into(), ..RoomRow::default() } }

    #[test]
    fn room_list_filters_and_orders() {
        let mut state = State { rooms: vec![room("Recent"), room("Starred"), room("Quiet"), room("Invite"), room("Space")], ..State::default() };
        state.rooms[1].favourite = true;
        state.rooms[2].low_priority = true;
        state.rooms[3].membership = Membership::Invited;
        state.rooms[4].is_space = true;
        state.space_children.insert("!Space:x".into(), vec!["!Quiet:x".into()]);
        let names = |space, search, filter| visible(&state, space, search, filter).iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(None, "", Filter::All), ["Invite", "Starred", "Recent", "Quiet"]);
        assert_eq!(grouped(&state, visible(&state, None, "", Filter::All)).len(), 8);
        assert_eq!(names(Some("!Space:x"), "", Filter::All), ["Quiet"]);
        assert_eq!(names(None, "STAR", Filter::All), ["Starred"]);
        assert_eq!(names(None, "", Filter::Invites), ["Invite"]);
    }

    #[test]
    fn rooms_go_into_their_sections() {
        let mut state = State { rooms: vec![room("b"), room("a"), room("Friend"), room("work")], ..State::default() };
        state.rooms[2].direct = true;
        let show = |state: &State| grouped(state, visible(state, None, "", Filter::All)).iter().map(|e| match e { Entry::Heading { tag, rooms, .. } => format!("{tag} {rooms}"), Entry::Room(r) => r.name.clone() }).collect::<Vec<_>>();
        let people = format!("{} 1", Sections::PEOPLE);
        assert_eq!(show(&state), [people.as_str(), "Friend", "chats 3", "b", "a", "work"]);
        state.common.sections.known = vec![Section { tag: "s1".into(), name: "Job".into() }, Section { tag: "s2".into(), name: "Empty".into() }];
        state.common.sections.order = ["s1", Sections::PEOPLE, "s2", Sections::CHATS].map(Into::into).into();
        state.tags.insert("!work:x".into(), "s1".into());
        state.settings.order = crate::settings::Order::Alphabet;
        assert_eq!(show(&state), ["s1 1", "work", people.as_str(), "Friend", "s2 0", "chats 2", "a", "b"]);
        state.settings.closed.insert("chats".into());
        assert_eq!(show(&state).len(), 6);
        state.common.sections.shown = false;
        assert_eq!(show(&state), ["a", "b", "Friend", "work"]);
        state.rooms[0].unread = 1;
        state.rooms[3].mentions = 1;
        state.settings.order = crate::settings::Order::Unread;
        assert_eq!(show(&state), ["work", "b", "a", "Friend"]);
    }

    #[test]
    fn call_tiles_fill_the_area_without_overlap() {
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(800.0, 400.0));
        for count in 0..=9 {
            let tiles = grid(area, count);
            assert_eq!(tiles.len(), count);
            for (i, a) in tiles.iter().enumerate() {
                assert!(area.expand(0.5).contains_rect(*a));
                assert!(tiles[..i].iter().all(|b| !a.shrink(1.0).intersects(*b)));
            }
        }
    }

    #[test]
    fn votes_respect_the_selection_limit() {
        let answer = |id: &str, mine| PollAnswer { id: id.into(), mine, ..PollAnswer::default() };
        let mut poll = Poll { max: 1, answers: vec![answer("a", true), answer("b", false), answer("c", false)], ..Poll::default() };
        assert_eq!(vote(&poll, "b"), ["b"]);
        assert!(vote(&poll, "a").is_empty());
        poll.max = 2;
        assert_eq!(vote(&poll, "b"), ["a", "b"]);
        poll.answers[1].mine = true;
        assert_eq!(vote(&poll, "c"), ["a", "b"]);
    }
}
