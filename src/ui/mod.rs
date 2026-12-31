//! The interface. Draws a [`State`] and returns the [`Command`]s it produced.
pub mod bidi;
mod call;
mod composer;
mod dialogs;
mod effects;
pub mod emoji;
mod header;
mod icon;
pub mod maths;
mod message;
mod notes;
mod parts;
mod picker;
mod preferences;
pub mod rich;
mod room;
mod rooms;
mod side;
pub mod theme;
mod threads;

use crate::{backend::Command, i18n::{self, t, tf}, links, model::*, settings::Look, spelling::Spelling};
use chrono::{Local, TimeZone};
use composer::Composer;
use dialogs::Dialog;
use icon::Icon;
use message::{Desk, message, timeline};
use parts::*;
use rooms::{Filter, visible};
use side::Side;
use std::{collections::HashMap, sync::atomic::{AtomicBool, Ordering}};
use egui::{class::HasClasses, TextureHandle, TextureOptions, Align, Align2, CentralPanel, Color32, CornerRadius, FontId, Frame, Key, Layout, Margin, Panel, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, vec2};
use theme::palette;

#[derive(Default)]
pub struct Interface {
    homeserver: String, user: String, password: String, token: String, registering: bool,
    list: rooms::List, lobby: Option<call::Lobby>,
    /// The camera and background that the lobby shows, once the backend was told.
    watching: Option<(String, String)>, seen: bool,
    /// Threads the user has nothing to do with are listed.
    others: bool,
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
    /// Since when the server can't be reached, if it can't.
    away: Option<f64>,
}

/// The server's sync ends every now and then and begins anew within about a second. Nobody has to know, so only what lasts
/// for so many seconds is told.
const PATIENCE: f64 = 10.0;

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
    pub fn new_window(&mut self) { self.textures.clear(); self.applied = None; self.stage.told = None; self.watching = None; self.away = None; }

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
        // Older messages may come between two attempts to draw the same picture. With two at most, it would be shown at the wrong place then.
        ctx.options_mut(|o| o.max_passes = const { std::num::NonZeroUsize::new(4).unwrap() });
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
        if !matches!(self.side, Side::Info | Side::Members) { self.side = Side::None; }
        self.looking.open = false;
        self.lobby = None;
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
        textures.retain(|k, _| state.pictures.contains_key(k) || (k == "call:preview" && matches!(state.preview, Preview::Seen(_))) || ((state.call.is_some() || state.playback.is_some() || state.reading.is_some()) && k.starts_with("call:")) || k.strip_prefix("moving:").is_some_and(|k| state.moving.iter().any(|m| m.0 == k)));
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
        // Someone's card is next to the conversation. Without one it is a dialog.
        if let Dialog::Person(id) = &self.dialog && !state.timeline.room.is_empty() {
            self.looking.person.clone_from(id);
            (self.dialog, self.side) = (Dialog::None, Side::Person);
            if state.thread.is_some() { out.push(Command::CloseThread); }
        }
        if state.call.is_none() { (self.stage.full, self.stage.small) = (false, false); }
        self.seen = false;
        self.layout(ui, state, &mut pics, out);
        let wanted = self.seen.then(|| (state.settings.camera.clone(), state.settings.calls.background.clone()));
        if self.watching != wanted { out.push(Command::Preview(wanted.is_some())); self.watching = wanted; }
        self.stage.tell(state.call.is_some(), out);
        self.dialogs(ui, state, &mut pics, out);
        out.extend(pics.wanted.into_iter().map(|(source, size)| Command::LoadPicture { source, size }));
        (self.textures, self.drawn) = (textures, drawn);
    }

    fn shortcuts(&mut self, ui: &mut Ui, state: &State, out: &mut Vec<Command>) {
        use egui::Modifiers as M;
        let key = |m, k| ui.input_mut(|i| i.consume_key(m, k));
        if key(M::COMMAND, Key::K) { self.dialog = Dialog::spotlight(); }
        if key(M::COMMAND, Key::F) && !state.timeline.room.is_empty() { self.side = Side::Info; self.looking.focus = true; if state.thread.is_some() { out.push(Command::CloseThread); } }
        if key(M::COMMAND, Key::Comma) { self.preferences = preferences::Page::open(state); self.dialog = Dialog::Settings; out.push(Command::Account(crate::backend::account::Action::Load)); }
        if key(M::COMMAND, Key::Slash) { self.dialog = Dialog::Help; }
        // The more keys, the earlier: these would match the ones with fewer as well.
        if key(M::COMMAND | M::SHIFT, Key::U) && !state.timeline.room.is_empty() { Self::pick_files(ui.ctx(), &state.timeline.room, false); }
        if key(M::COMMAND | M::ALT, Key::H) { self.list.space = None; }
        if key(M::COMMAND, Key::Period) && !state.timeline.room.is_empty() { self.side = if self.side == Side::None { Side::Info } else { Side::None }; }
        if key(M::COMMAND, Key::Q) { ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("quit"), true)); ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close); }
        if let Some(call) = &state.call {
            if key(M::COMMAND, Key::D) { out.push(Command::MuteMicrophone(call.mic)); }
            if key(M::COMMAND, Key::E) { out.push(Command::Camera(!call.camera)); }
        }
        if key(M::SHIFT, Key::Escape) { out.extend(state.rooms.iter().filter(|r| r.unread > 0 || r.marked_unread).map(|r| Command::MarkUnread { room: r.id.clone(), on: false })); }
        let fresh = if key(M::ALT | M::SHIFT, Key::ArrowDown) { 1 } else if key(M::ALT | M::SHIFT, Key::ArrowUp) { -1 } else { 0isize };
        if fresh != 0 {
            let shown = visible(state, self.list.space.as_deref(), self.list.filter);
            let now = shown.iter().position(|r| r.id == state.timeline.room).map_or(-1, |i| i as isize);
            let news = |r: &RoomRow| r.unread > 0 || r.marked_unread;
            let next = if fresh > 0 { shown.iter().skip((now + 1) as usize).find(|r| news(r)) } else { shown.iter().take(now.max(0) as usize).rev().find(|r| news(r)) };
            if let Some(room) = next { self.open(room.id.clone(), out); }
        }
        let step = if key(M::ALT, Key::ArrowDown) { 1 } else if key(M::ALT, Key::ArrowUp) { -1 } else { 0isize };
        if step != 0 {
            let shown = visible(state, self.list.space.as_deref(), self.list.filter);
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
        let cut_off = self.cut_off(ui, state);
        if let Some(error) = &state.error { bar(ui, "error", Tone::Bad, &i18n::said(error), false, |ui| if text_button(ui, t("Dismiss")) { out.push(Command::ClearError); }); }
        else if let Some(notice) = &state.notice { bar(ui, "notice", Tone::Good, &i18n::said(notice), false, |ui| if text_button(ui, t("Dismiss")) { out.push(Command::ClearNotice); }); }
        else if cut_off && state.connection == Connection::Offline { bar(ui, "offline", Tone::Bad, t("You're offline. Messages will be sent when the connection returns."), false, |_| {}); }
        else if cut_off { bar(ui, "connecting", Tone::Info, t("Connecting…"), false, |_| {}); }
        if let Some((version, page)) = &state.update { bar(ui, "update", Tone::Info, &tf("Tessera {} is out.", &[version]), false, |ui| {
            if text_button(ui, t("Open the download page")) { ui.ctx().open_url(egui::OpenUrl::new_tab(page)); }
            if text_button(ui, t("Dismiss")) { out.push(Command::ClearUpdate); }
        }); }
        if let Some((_, user)) = &state.unsure { bar(ui, "unsure", Tone::Info, &tf("Nobody called {} could be found. Is the address right?", &[user]), false, |ui| {
            if text_button(ui, t("Invite anyway")) { out.push(Command::InviteAnyway(true)); }
            if text_button(ui, t("Cancel")) { out.push(Command::InviteAnyway(false)); }
        }); }
        self.toasts(ui, state, out);
        let here = state.call.as_ref().filter(|c| c.room == state.timeline.room);
        if self.stage.full && let Some(call) = here {
            CentralPanel::default().frame(Frame::new().fill(p.page)).show(ui, |ui| self.stage.show(ui, call, state, pics, out));
            return;
        }
        let wide = state.settings.wide_rail;
        Panel::left(egui::Id::unique(("spaces", wide))).resizable(false).exact_size(if wide { 252.0 } else { 68.0 }).frame(Frame::new().fill(p.rail).inner_margin(Margin::same(14))).show(ui, |ui| self.rail(ui, state, pics, out));
        Panel::left("rooms").default_size(350.0).size_range(240.0..=460.0).frame(Frame::new().fill(p.side)).show(ui, |ui| self.rooms(ui, state, pics, out));
        if let Some(call) = state.call.as_ref().filter(|c| c.room != state.timeline.room || self.stage.small) { self.floating_call(ui, call, state, pics, out); }
        let Some(room) = state.rooms.iter().find(|r| r.id == state.timeline.room) else {
            CentralPanel::default().frame(Frame::new().fill(p.page)).show(ui, |ui| self.welcome(ui, state, pics, out));
            return;
        };
        if room.membership != Membership::Joined { CentralPanel::default().frame(Frame::new().fill(p.page)).show(ui, |ui| self.invitation(ui, room, state, pics, out)); return; }
        Panel::top("room-header").exact_size(64.0).frame(Frame::new().fill(p.page).inner_margin(Margin { left: 16, right: 16, top: 0, bottom: 0 })).show(ui, |ui| self.header(ui, room, state, pics, out));
        // A call takes the place of the conversation, which then is beside it. A room about its call opens at its door.
        let call = here.filter(|_| !self.stage.small);
        let door = here.is_none() && (room.video || self.lobby.as_ref().is_some_and(|l| l.room == room.id));
        if call.is_none() && !door && self.side == Side::Chat { self.side = Side::None; }
        let mut link = None;
        // Where two don't fit next to each other, what was opened last has all the room until it is closed.
        let alone = ui.available_width() < 560.0 && (state.thread.is_some() || self.side != Side::None);
        if let Some((_, thread)) = &state.thread {
            aside(ui, alone, Panel::right("thread").default_size(380.0).size_range(300.0..=600.0), Frame::new().fill(p.page), |ui| {
                Panel::top("thread-title").exact_size(64.0).frame(Frame::new().inner_margin(Margin::symmetric(16, 0))).show(ui, |ui| {
                    let (closed, back) = side::title(ui, t("Thread"), true);
                    if closed || back { out.push(Command::CloseThread); }
                    if closed { self.side = Side::None; } else if back && self.side != Side::Threads { self.beside(Side::Threads, room, state, out); }
                });
                self.composer(ui, true, t("Reply to thread…"), state, pics, out);
                let seen = timeline(ui, thread, &mut Desk { pics, out, composer: &mut self.thread, dialog: &mut self.dialog, link: &mut link, thread: true });
                self.mark_read(state, thread, true, seen, out);
            });
        } else if self.side != Side::None {
            aside(ui, alone, Panel::right("side").default_size(340.0).size_range(300.0..=560.0), Frame::new().fill(p.page), |ui| self.side(ui, room, state, pics, &mut link, out));
        }
        if !alone { CentralPanel::default().frame(Frame::new().fill(p.page)).show(ui, |ui| {
            if let Some(call) = call { return self.stage.show(ui, call, state, pics, out); }
            if door { return self.door(ui, room, state, pics, out); }
            if self.looking.open { return self.found(ui, room, state, pics, out); }
            self.composer(ui, false, if room.encrypted { t("Send a message…") } else { t("Send an unencrypted message…") }, state, pics, out);
            // Its place is kept while nobody types, or the conversation would go up and down each time.
            if state.settings.view.typing {
                Panel::bottom("typing").show_separator_line(false).exact_size(20.0).frame(Frame::new().inner_margin(Margin { left: 82, right: 18, top: 0, bottom: 4 })).show(ui, |ui| if !state.timeline.typing.is_empty() { ui.add(egui::Label::new(RichText::new(typing(&state.timeline.typing)).small().color(p.muted)).truncate()); });
            }
            for changed in &state.changed {
                let words = tf(if changed.verified { "The identity of {} was reset, although you had verified it. Verify them again, or go on without that." } else { "The identity of {} was reset. Ask them about it if you didn't expect that." }, &[&changed.name]);
                bar(ui, ("identity", &changed.user_id), if changed.verified { Tone::Bad } else { Tone::Info }, &words, true, |ui| {
                    if text_button(ui, t("Verify")) { out.push(Command::Verify(Some(changed.user_id.clone()))); }
                    if text_button(ui, if changed.verified { t("Go on without verification") } else { t("OK") }) { out.push(Command::AcceptIdentity(changed.user_id.clone())); }
                });
            }
            self.banner(ui, room, state, out);
            let seen = timeline(ui, &state.timeline, &mut Desk { pics, out, composer: &mut self.main, dialog: &mut self.dialog, link: &mut link, thread: false });
            self.mark_read(state, &state.timeline, false, seen, out);
            self.effects.watch(state, ui.input(|i| i.time));
            self.effects.paint(ui, ui.max_rect());
        }); }
        if let Some(link) = link { self.follow(ui.ctx(), &link, state, out); }
    }

    /// Whether the server couldn't be reached for a while.
    fn cut_off(&mut self, ui: &Ui, state: &State) -> bool {
        if state.connection == Connection::Online { self.away = None; return false; }
        let now = ui.input(|i| i.time);
        let left = PATIENCE - (now - *self.away.get_or_insert(now));
        if left > 0.0 { ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left)); }
        left <= 0.0
    }

    /// What the account wants to know, on a card at the upper left. The most urgent one comes first.
    fn toasts(&mut self, ui: &mut Ui, state: &State, out: &mut Vec<Command>) {
        if state.ringing.is_some() { return; }
        if let Some(new) = state.new_devices.first() {
            let name = if new.name.is_empty() { &new.id } else { &new.name };
            toast(ui, "new-session", Icon::Devices, t("New login. Was this you?"), |ui| {
                ui.label(tf("Someone signed in to your account: {}. Was that you?", &[name])).on_hover_text(format!("{}  {}", new.id, new.address));
                if text_button(ui, t("Verify")) { out.push(Command::VerifySession(new.id.clone())); }
                ui.horizontal(|ui| {
                    let half = (ui.available_width() - 8.0) / 2.0;
                    if labelled(ui, Icon::Close, t("No"), half, false) {
                        self.show_settings(preferences::Page::sessions(state), out);
                        out.push(Command::Account(crate::backend::account::Action::LoadDevices));
                    }
                    if labelled(ui, Icon::Check, t("Yes, that was me"), half, true) { out.push(Command::AcceptSessions); }
                });
            });
        } else if state.unverified && !self.later {
            toast(ui, "unverified", Icon::Key, t("Verify this session"), |ui| {
                ui.label(t("Verify this session to read older messages and show others it's yours."));
                let wide = ui.available_width();
                if primary(ui, t("Verify with another session"), wide) { out.push(Command::Verify(None)); }
                ui.horizontal(|ui| {
                    let half = (ui.available_width() - 8.0) / 2.0;
                    if ui.add(egui::Button::new(t("Use key")).min_size(vec2(half, 36.0))).on_hover_text(t("Recovery key")).clicked() { self.show_settings(preferences::Page::encryption(state), out); }
                    if ui.add(egui::Button::new(t("Later")).min_size(vec2(half, 36.0))).clicked() { self.later = true; }
                });
            });
        }
    }

    /// A room that one was invited to, or asked to get into.
    fn invitation(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let knocked = room.membership == Membership::Knocked;
        let who = room.inviter.as_ref().map(|u| named(state, u));
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.add_space((ui.available_height() * 0.5 - 190.0).max(24.0));
            ui.label(RichText::new(if knocked { tf("You asked to join {}", &[&bidi::line(&room.name)]) } else if room.direct { tf("Do you want to chat with {}?", &[&bidi::line(who.as_deref().unwrap_or(&room.name))]) } else { tf("Do you want to join {}?", &[&bidi::line(&room.name)]) }).size(24.0).family(theme::bold_family()));
            avatar(ui, &room.id, &room.name, state.face(room), 64.0, pics);
            if knocked { ui.label(t("Someone in the room has to let you in.")); }
            else if let (Some(who), Some(id)) = (&who, &room.inviter) {
                ui.label(tf("{} invited you", &[who]));
                if who != id { ui.label(RichText::new(id).small().color(p.muted)); }
            } else { ui.label(t("You've been invited to this room.")); }
            if !room.topic.is_empty() { ui.scope(|ui| { ui.set_max_width(480.0); ui.add(egui::Label::new(RichText::new(&room.topic).color(p.muted)).wrap()); }); }
            ui.add_space(8.0);
            if !knocked && primary(ui, if room.direct { t("Start chatting") } else { t("Accept") }, 240.0) { out.push(Command::Join(room.id.clone())); }
            if ui.add(egui::Button::new(if knocked { t("Take back the request") } else { t("Decline") }).min_size(vec2(240.0, 36.0))).clicked() { out.push(Command::Leave(room.id.clone())); }
            if !knocked && let Some(id) = &room.inviter && ui.add(egui::Button::new(RichText::new(t("Decline and block")).color(p.alert)).min_size(vec2(240.0, 36.0))).clicked() {
                out.push(Command::Account(crate::backend::account::Action::Ignore { user: id.clone(), on: true }));
                out.push(Command::Leave(room.id.clone()));
            }
        });
    }

    fn show_settings(&mut self, page: preferences::Page, out: &mut Vec<Command>) {
        self.preferences = page;
        self.dialog = Dialog::Settings;
        out.push(Command::Account(crate::backend::account::Action::Load));
    }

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
    if over && enabled { ui.painter().circle_filled(rect.center(), size / 2.0, p.raised); }
    icon::paint(ui.painter(), icon::within(rect, (size * 0.75).round()), icon, if !enabled { p.faint } else if on { p.accent } else if over { touched } else { usual });
    response.on_hover_text(label)
}

/// A row of a menu or list, with an icon in front.
fn item(ui: &mut Ui, icon: Icon, label: &str, color: Color32) -> egui::Response {
    tight(ui);
    let p = palette(ui.ctx());
    let color = if ui.is_enabled() { color } else { p.faint };
    let response = ui.add(egui::Button::new(RichText::new(label).family(theme::medium_family()).color(color)).frame_when_inactive(false).min_size(vec2(across(ui), 40.0)).with_class(theme::ROW).with_class(theme::ICON));
    icon::paint(ui.painter(), icon::before(response.rect), icon, if color == p.text { p.muted } else { color });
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
fn mark_trusted(ui: &Ui, rect: Rect, id: egui::Id) {
    icon::badge(ui.painter(), rect, palette(ui.ctx()).good);
    let response = ui.interact(rect, id.with("trusted"), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, t("Verified person")));
    response.on_hover_text(t("You verified this person's keys."));
}

/// How long something took.
fn lasted(ms: u64) -> String {
    let s = ms / 1_000;
    match (s / 3_600, s / 60 % 60, s % 60) { (0, 0, s) => format!("{s}s"), (0, m, s) => format!("{m}m {s}s"), (h, m, s) => format!("{h}h {m}m {s}s") }
}

/// A page of a dialog, in the list at its side.
fn tab(ui: &mut Ui, icon: Icon, label: &str, open: bool) -> bool {
    let button = egui::Button::selectable(open, RichText::new(label).family(theme::medium_family())).min_size(vec2(200.0, 40.0)).with_class(theme::TAB).with_class(theme::ICON);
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

/// Something next to the conversation, or in its place.
fn aside(ui: &mut Ui, alone: bool, panel: Panel, frame: Frame, add: impl FnOnce(&mut Ui)) {
    if alone { CentralPanel::default().frame(frame).show(ui, add); } else { panel.frame(frame).show(ui, add); }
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
    let galley = ui.painter().layout_no_wrap(text.into(), FontId::proportional(15.0), color);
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
/// A day above its messages. The last two have names of their own.
fn day_name(ms: u64) -> String {
    let (Some(then), Some(now)) = (local(ms), local(now_ms())) else { return String::new() };
    match (now.date_naive() - then.date_naive()).num_days() {
        0 => t("Today").into(),
        1 => t("Yesterday").into(),
        2..=6 => then.format_localized("%A", i18n::locale()).to_string(),
        _ => then.format_localized("%a, %-d %b %Y", i18n::locale()).to_string(),
    }
}
fn when(ms: u64) -> String { local(ms).map(|t| t.format_localized(if Some(t.date_naive()) == local(now_ms()).map(|n| n.date_naive()) { hours() } else { "%-d %b" }, i18n::locale()).to_string()).unwrap_or_default() }
fn size(bytes: u64) -> String { match bytes { 0..1_000 => format!("{bytes} B"), 1_000..1_000_000 => format!("{} kB", bytes / 1_000), _ => format!("{:.1} MB", bytes as f64 / 1e6) } }
fn typing(names: &[String]) -> String { match names { [a] => tf("{} is typing…", &[a]), [a, b] => tf("{} and {} are typing…", &[a, b]), [a, rest @ ..] => tf("{} and {} others are typing…", &[a, &rest.len().to_string()]), [] => String::new() } }

fn modal(ui: &Ui, name: &str) -> egui::Modal { egui::Modal::new(egui::Id::unique(name)).frame(Frame::popup(ui.style()).corner_radius(12).inner_margin(28)) }

#[cfg(test)]
mod tests {
    use super::{*, call::grid, message::vote, rooms::{Entry, grouped}};

    fn room(name: &str) -> RoomRow { RoomRow { id: format!("!{name}:x"), name: name.into(), ..RoomRow::default() } }

    #[test]
    fn room_list_filters_and_orders() {
        let mut state = State { rooms: vec![room("Recent"), room("Starred"), room("Quiet"), room("Invite"), room("Space")], ..State::default() };
        state.rooms[1].favourite = true;
        state.rooms[2].low_priority = true;
        state.rooms[3].membership = Membership::Invited;
        state.rooms[4].is_space = true;
        state.space_children.insert("!Space:x".into(), vec!["!Quiet:x".into()]);
        let names = |space, filter| visible(&state, space, filter).iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(None, Filter::All), ["Starred", "Invite", "Recent", "Quiet"]);
        assert_eq!(grouped(&state, visible(&state, None, Filter::All)).len(), 7);
        assert_eq!(names(Some("!Space:x"), Filter::All), ["Quiet"]);
        assert_eq!(names(None, Filter::Invites), ["Invite"]);
    }

    #[test]
    fn rooms_go_into_their_sections() {
        let mut state = State { rooms: vec![room("b"), room("a"), room("Friend"), room("work")], ..State::default() };
        state.rooms[2].direct = true;
        let show = |state: &State| grouped(state, visible(state, None, Filter::All)).iter().map(|e| match e { Entry::Heading { tag, rooms, .. } => format!("{tag} {rooms}"), Entry::Room(r) => r.name.clone() }).collect::<Vec<_>>();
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
        for count in 0..=30 {
            let tiles = grid(area, count);
            assert_eq!(tiles.len(), count);
            for (i, a) in tiles.iter().enumerate() {
                // Many of them go on below, where one scrolls to.
                assert!(a.left() > -0.5 && a.right() < 800.5 && a.width() > 100.0, "{count}: {a}");
                assert!(count > 4 || area.expand(0.5).contains_rect(*a), "{count}: {a}");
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
