//! Owns the Matrix client. The interface sends [`Command`]s and draws the
//! [`State`] published here; it never waits for the network.
pub mod account;
pub mod compose;
mod convert;
mod find;
mod clean;
pub mod lists;
pub mod common;
mod keyring;
mod link;
mod pictures;
pub mod rooms;
mod web;
mod widgets;
mod security;
mod people;
mod threads;
mod uploads;
mod calls;
pub mod session;

use crate::{desktop, media, settings::Settings, call::{engine::{self, Control, Input}, legacy, signal::{self, DECLINE_EVENT, MEMBER_EVENT, NOTIFY_EVENT}}, model::*};
use anyhow::{Context as _, Result, bail};
use eyeball_im::VectorDiff;
use futures_util::StreamExt;
use matrix_sdk_base::store::{ComposerDraft, ComposerDraftType};
use matrix_sdk::{
    media::{MediaFormat, MediaRequestParameters}, sync::Notification,
    Client, Room, RoomMemberships, RoomState, SessionChange,
    deserialized_responses::SyncOrStrippedState,
    room::edit::EditedContent,
    ruma::{
        EventId, OwnedEventId, OwnedRoomId, RoomId, UserId,
        api::client::{receipt::create_receipt::v3::ReceiptType, room::create_room::v3 as create_room},
        events::{poll::unstable_response::UnstablePollResponseEventContent,
            room::message::{RoomMessageEventContent, RoomMessageEventContentWithoutRelation}, space::child::SpaceChildEventContent},
    },
};
use matrix_sdk_ui::{sync_service::{self, SyncService}, timeline::{TimelineItem, LatestEventValue, RoomExt, Timeline as SdkTimeline, TimelineDetails, TimelineEventFocusThreadMode, TimelineEventItemId, TimelineFocus}};
use std::{collections::{BTreeMap, HashSet}, path::PathBuf, sync::{Arc, Mutex, MutexGuard}, time::{Duration, Instant}};
use tokio::{sync::mpsc, task::JoinHandle};

#[derive(Clone, Debug)]
// There are only ever a few of them at a time.
#[allow(clippy::large_enum_variant)]
pub enum Command {
    SignIn { homeserver: String, user: String, password: String },
    SignInWithBrowser { homeserver: String, create: bool },
    /// Asks how the server takes new accounts.
    LookUp(String),
    SignUp { homeserver: String, user: String, password: String, token: String },
    CancelSignIn,
    SignOut,
    OpenRoom(String),
    OpenThread(String),
    CloseThread,
    LoadOlder { thread: bool },
    Send { text: String, reply_to: Option<String>, thread: bool },
    Edit { event_id: String, text: String, thread: bool },
    Compose { action: compose::Action, reply_to: Option<String>, thread: bool },
    /// Stops sending a file, or forgets one that couldn't be sent.
    StopUpload(u64),
    RetryUpload(u64),
    React { event_id: String, key: String, thread: bool },
    Delete { event_id: String, thread: bool },
    Vote { event_id: String, answers: Vec<String>, thread: bool },
    Pin { event_id: String, pinned: bool },
    MarkRead { thread: bool },
    DeclineCall,
    Typing(bool),
    Join(String),
    Leave(String),
    Favourite { room: String, on: bool },
    LowPriority { room: String, on: bool },
    MarkUnread { room: String, on: bool },
    Invite { room: String, user: String },
    /// After the question whether someone unknown should be invited.
    InviteAnyway(bool),
    /// Which time it is where someone lives.
    AskZone(String),
    Kick { room: String, user: String, reason: String },
    Ban { room: String, user: String, reason: String },
    CreateRoom { name: String, topic: String, encrypted: bool, public: bool, space: bool, video: bool },
    StartDirect(String),
    SetRoomName { room: String, name: String },
    SetRoomTopic { room: String, topic: String },
    SetDisplayName(String),
    StartCall { room: String, video: bool },
    /// Lets every member take part in calls, not just moderators.
    AllowCalls(String),
    MuteMicrophone(bool),
    Camera(bool),
    ShareScreen(bool),
    /// One of the screens and windows in [`Call::screens`].
    ShareFrom(String),
    /// Tells the call how large it is drawn.
    CallView(engine::Shown),
    /// Stops playing someone in the call, here only.
    Silence { user: String, device: String, on: bool },
    /// Stops receiving the screen someone shares, here only.
    HideScreen { user: String, device: String, on: bool },
    /// Plays someone in the call louder or quieter, here only. In percent.
    Loudness { user: String, device: String, percent: u32 },
    /// Hears nobody in the call for a while.
    Deafen(bool),
    /// Makes the other one wait in a direct call.
    HoldCall(bool),
    Browse { query: String, server: String },
    /// Without a level it is the one from the account's settings.
    SetNotify { room: String, level: Option<Notify> },
    LeaveCall,
    /// Another person, or with `None` this session.
    Verify(Option<String>),
    AcceptVerification,
    /// Whether both sides show the same, or whether the other one was content with the scanned code.
    CompareResult(bool),
    /// Colours made for Element, from the web.
    FetchTheme(String),
    ClearUpdate,
    /// Another account in a window of its own.
    OpenProfile(String),
    /// Choices kept in the account.
    Common(common::Action),
    /// Compares pictures instead of having the code scanned.
    CompareInstead,
    /// Shows a code that signs another device in.
    ShareSignIn,
    /// Shows a code here, for a device that is signed in already.
    SignInWithCode(String),
    /// What the other device showed after scanning.
    LinkDigits(u8),
    CloseLink,
    CloseVerification,
    CreateRecoveryKey,
    DismissRecoveryKey,
    Recover(String),
    LoadPicture { source: String, size: u32 },
    Save { source: String, path: PathBuf },
    /// A new token for this session, with its keys kept. Without a password the browser asks.
    SignInAgain(String),
    /// Leaves the conversation on screen if it is this one.
    CloseRoom(String),
    /// Keeps what is being written; an empty text forgets it.
    Draft { room: String, text: String },
    /// Compares one of the user's other sessions with this one.
    VerifySession(String),
    /// The new sessions are the user's own.
    AcceptSessions,
    /// Goes on with someone's new identity.
    AcceptIdentity(String),
    ShowHistory(String),
    ClearHistory,
    /// Looks whether a picture moves.
    LoadMoving(String),
    PlaySilently(Media),
    /// Shows a page of a PDF file, the first being 0.
    Read { media: Media, page: u32 },
    CloseReading,
    ClearError,
    ClearNotice,
    ClearRaw,
    ClearAsk,
    Account(account::Action),
    Room { room: String, action: rooms::Action },
    /// Shows a message with what was said around it.
    OpenAt { room: String, event_id: String },
    OpenDate { room: String, ms: u64 },
    LoadNewer,
    Search { query: String, room: Option<String> },
    FindPeople(String),
    PreviewLink(String),
    LoadStickers,
    UsedEmoji(String),
    Configure(Settings),
    Play(Media),
    Playing(Order),
    Record,
    /// Sends the recording, or throws it away.
    FinishRecording { send: bool, reply_to: Option<String>, thread: bool },
    RaiseHand(bool),
    CallReaction(String),
    Knock { room: String, reason: String },
    /// Lists microphones, speakers and cameras.
    FindDevices,
    /// Shows what the camera in the settings sees.
    Preview(bool),
    StartDirectCall { room: String, video: bool },
    AnswerDirectCall,
    OpenWidget { room: String, widget: Widget },
    AnswerWidget(bool),
    Copied,
}

#[derive(Clone, Copy, Debug)]
pub enum Order { Pause(bool), Seek(u64), Speed(f32), Stop }

type Repaint = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Shared { state: Arc<Mutex<State>>, repaint: Repaint, input: InputFactory, /** No sound devices, for tests. */ silent: bool, line: legacy::Line, offer: Arc<Mutex<Option<legacy::Offer>>>, widget: widgets::Answer, /** The server no longer knows this session. */ over: Arc<tokio::sync::Notify>, /** Rooms or their members are different now. */ people: Arc<tokio::sync::watch::Sender<()>>,
    /** The call that is running, or saying goodbye. */ call: Arc<Mutex<Option<mpsc::UnboundedSender<Control>>>>,
    /** For work beside the others that leads to another command. */ commands: mpsc::WeakUnboundedSender<Command>, digits: link::Digits,
    /** Whether somebody uses the window. */ focus: Arc<tokio::sync::watch::Sender<bool>>, /** Told about every change. */ stirred: Arc<tokio::sync::Notify> }

impl Shared {
    fn update(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock().unwrap());
        self.stir();
    }

    /// As [`Self::update`], but only draws again if something is different afterwards, which the closure tells.
    fn change(&self, f: impl FnOnce(&mut State) -> bool) {
        let changed = f(&mut self.state.lock().unwrap());
        if changed { self.stir(); }
    }

    fn stir(&self) { self.stirred.notify_one(); (self.repaint)(); }

    fn then(&self, command: Command) { if let Some(tx) = self.commands.upgrade() { let _ = tx.send(command); } }
}

/// Waits until somebody uses the window, or nobody does any more.
async fn used(focus: &mut tokio::sync::watch::Receiver<bool>, on: bool) { let _ = focus.wait_for(|now| *now == on).await; }

/// What goes to the call itself.
fn control(command: Command) -> Result<Control, Box<Command>> {
    Ok(match command {
        Command::MuteMicrophone(muted) => Control::Microphone(!muted),
        Command::Camera(on) => Control::Camera(on),
        Command::ShareScreen(on) => Control::Screen { on, source: String::new() },
        Command::ShareFrom(source) => Control::Screen { on: true, source },
        Command::RaiseHand(on) => Control::Hand(on),
        Command::CallReaction(emoji) => Control::Reaction(emoji),
        Command::CallView(shown) => Control::Shown(shown),
        Command::Silence { user, device, on } => Control::Silence { user, device, on },
        Command::HideScreen { user, device, on } => Control::HideScreen { user, device, on },
        Command::Loudness { user, device, percent } => Control::Loudness { user, device, percent },
        Command::Deafen(on) => Control::Deafen(on),
        Command::HoldCall(on) => Control::Hold(on),
        Command::LeaveCall => Control::Leave,
        other => return Err(Box::new(other)),
    })
}

pub struct Backend { tx: mpsc::UnboundedSender<Command>, shared: Shared }

impl Backend {
    pub fn start(repaint: impl Fn() + Send + Sync + 'static) -> Self {
        Self::launch(repaint, Arc::new(|| Input::Microphone), false)
    }

    /// As [`Self::start`], with something other than the microphone for calls.
    pub fn with_input(repaint: impl Fn() + Send + Sync + 'static, input: InputFactory) -> Self { Self::launch(repaint, input, true) }

    fn launch(repaint: impl Fn() + Send + Sync + 'static, input: InputFactory, silent: bool) -> Self {
        crate::call::prepare();
        let (tx, rx) = mpsc::unbounded_channel();
        let shared = Shared { state: Arc::default(), repaint: Arc::new(repaint), input, silent, line: Default::default(), offer: Arc::default(), widget: Default::default(), over: Arc::default(), people: Arc::new(tokio::sync::watch::channel(()).0), call: Arc::default(), commands: tx.downgrade(), digits: Default::default(), focus: Arc::new(tokio::sync::watch::channel(false).0), stirred: Arc::default() };
        // Known before the first picture is drawn.
        if let Ok(dir) = session::data_dir() { shared.state.lock().unwrap().settings = crate::settings::load(&dir); }
        let worker = shared.clone();
        std::thread::Builder::new().name("backend".into()).spawn(move || {
            // Decrypting and reading the store keep a thread busy; with too few of them a click waits for the sync.
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(3, 4));
            let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(threads).enable_all().build().expect("async runtime");
            runtime.block_on(run(worker, rx));
        }).expect("backend thread");
        Self { tx, shared }
    }

    pub fn state(&self) -> MutexGuard<'_, State> { self.shared.state.lock().unwrap() }

    /// Something to do that came from outside the window.
    pub fn ask(&self, ask: Ask) { self.shared.update(|s| s.ask = Some(ask)); }

    pub fn set_focused(&self, focused: bool) {
        self.shared.state.lock().unwrap().focused = focused;
        self.shared.focus.send_if_modified(|f| std::mem::replace(f, focused) != focused);
    }

    /// Muting and hanging up go straight to the call, and never wait for what was asked before.
    pub fn send(&self, command: Command) {
        let running = self.shared.call.lock().unwrap().clone().filter(|c| !c.is_closed());
        let command = match running { Some(call) => match control(command) { Ok(control) => { let _ = call.send(control); return; } Err(other) => *other }, None => command };
        let _ = self.tx.send(command);
    }

    /// Whether a call is still running, or telling the others that we left.
    pub fn in_call(&self) -> bool { self.shared.call.lock().unwrap().as_ref().is_some_and(|c| !c.is_closed()) }
}

/// Stops its task when dropped, so changing rooms cannot leak listeners.
struct Task(JoinHandle<()>);
impl Drop for Task { fn drop(&mut self) { self.0.abort(); } }

struct Open { timeline: Arc<SdkTimeline>, _tasks: Vec<Task> }

struct Session { client: Client, sync: Arc<SyncService>, room: Option<Open>, thread: Option<Open>, player: Arc<Mutex<Playing>>, recorder: Option<media::Recorder>, widget: Option<Task>, /** Signing in another device. */ link: Option<Task>, preview: crate::call::preview::Preview, active: security::Active, uploads: uploads::Uploads, _tasks: Vec<Task> }

/// The number grows with everything that is played, so that a slow download can't replace something newer.
#[derive(Default)]
struct Playing { turn: u64, player: Option<media::Player> }

impl Playing { fn next(&mut self) -> u64 { self.player = None; self.turn += 1; self.turn } }

/// Makes the audio source for a new call.
pub type InputFactory = Arc<dyn Fn() -> Input + Send + Sync>;

async fn run(shared: Shared, mut rx: mpsc::UnboundedReceiver<Command>) {
    let mut session = None;
    let _outside = (!shared.silent).then(|| Task(tokio::spawn(outside(shared.clone()))));
    clear_copies();
    let restored = async {
        match session::restore(&session::data_dir()?).await? {
            Some(client) => Ok::<_, anyhow::Error>(Some(Session::start(client, &shared).await?)),
            None => Ok(None),
        }
    }.await;
    match restored {
        Ok(found) => session = found,
        Err(e) => shared.update(|s| s.error = Some(format!("Couldn't restore your session: {e:#}"))),
    }
    let screen = if session.is_some() { Screen::Main } else { Screen::SignedOut };
    shared.update(|s| s.screen = screen);

    loop {
        let command = tokio::select! {
            // First, so that a late notice can't end the session that comes next.
            biased;
            () = shared.over.notified() => {
                // Signed out from another session. What's stored here can't be used any more.
                let Some(ended) = session.take() else { continue };
                // Without this it would go on asking the server, even with the session gone.
                ended.sync.stop().await;
                drop(ended);
                if let Err(e) = session::data_dir().and_then(|d| session::forget(&d)) { tracing::error!("couldn't delete the old session: {e:#}"); }
                signed_out(&shared, Some("This session was signed out from elsewhere.".into()));
                continue;
            }
            command = rx.recv() => match command { Some(command) => command, None => break },
        };
        let browser = matches!(command, Command::SignInWithBrowser { .. } | Command::SignInWithCode(_) | Command::SignUp { .. } | Command::SignInAgain(_));
        let result = tokio::select! {
            result = handle(&shared, &mut session, command) => result,
            // The browser may never come back, so this one can be given up.
            () = cancelled(&shared, &mut rx), if browser => { shared.update(|s| { s.busy = false; s.link = None; }); Ok(()) }
        };
        if let Err(e) = result {
            tracing::warn!("command failed: {e:#}");
            shared.update(|s| { s.error = Some(format!("{e:#}")); s.busy = false; s.link = None; });
        }
    }
}

async fn cancelled(shared: &Shared, rx: &mut mpsc::UnboundedReceiver<Command>) {
    while let Some(command) = rx.recv().await { match command { Command::CancelSignIn | Command::CloseLink => return, Command::LinkDigits(number) => link::digits(shared, number), _ => {} } }
}

/// Folder for decrypted copies that only exist while they play.
fn copies() -> Result<PathBuf> { Ok(session::data_dir()?.join("playing")) }

/// Keeps a picture from the clipboard until it is sent.
pub fn keep_pasted(size: [usize; 2], pixels: Vec<u8>) -> Result<PathBuf> {
    let path = new_copy(".png")?;
    let image = image::RgbaImage::from_raw(size[0] as u32, size[1] as u32, pixels).context("the picture is incomplete")?;
    image.save(&path)?;
    Ok(path)
}

/// Copies left behind by a crash.
fn clear_copies() { if let Ok(dir) = copies() { let _ = std::fs::remove_dir_all(dir); } }

fn new_copy(end: &str) -> Result<PathBuf> {
    let dir = copies()?;
    session::private_folder(&dir)?;
    Ok(dir.join(format!("{:016x}{end}", rand::random::<u64>())))
}

use crate::model::now_ms as millis;

/// Keeps the tray icon and the badge up to date.
async fn outside(shared: Shared) {
    let asked: desktop::Asked = { let shared = shared.clone(); Arc::new(move |ask| shared.update(|s| s.ask = Some(ask))) };
    let _door = desktop::listen(asked.clone()).await;
    let badge = desktop::Badge::new().await;
    let (mut tray, mut last, mut calling, mut updated) = (None::<desktop::Tray>, None, false, None::<Instant>);
    // Since when no panel shows icons, and when to look again. A panel that only restarts is back within seconds.
    let (begun, mut away, mut look) = (Instant::now(), None::<Instant>, Instant::now());
    // What was freed stays with the program unless it is asked for. Signing in and calls leave the most behind.
    let mut tidy = Some(begun + Duration::from_secs(30));
    loop {
        let turn = Instant::now();
        let (wanted, call, updates, now) = {
            let s = shared.state.lock().unwrap();
            let rooms = || s.rooms.iter().filter(|r| !r.muted);
            (s.settings.tray, s.call.is_some(), s.settings.updates, (rooms().any(|r| r.unread > 0 || r.marked_unread || r.membership == Membership::Invited), rooms().map(|r| r.mentions).sum::<u64>()))
        };
        // What a call used is only let go of a moment after its end.
        if calling && !call { tidy = Some(turn + Duration::from_secs(5)); }
        calling = call;
        if tidy.is_some_and(|t| t <= turn) { tidy = None; tokio::task::spawn_blocking(crate::desktop::give_back); }
        if updates && updated.is_none_or(|l| l.elapsed().as_secs() > 86_400) {
            updated = Some(turn);
            let status = shared.clone();
            tokio::spawn(async move { match web::newer().await { Ok(found) => status.update(|s| s.update = found), Err(e) => tracing::info!("couldn't look for a newer version: {e:#}") } });
        }
        let shown = desktop::tray_shown();
        if look <= turn {
            away = if !wanted || badge.tray_host().await { None } else { away.or(Some(turn)) };
            // The desktop itself may only be starting.
            look = turn + Duration::from_secs(match away { Some(_) if begun.elapsed().as_secs() < 30 => 1, Some(_) => 10, None => 30 });
        }
        match (&mut tray, wanted) {
            // Nobody would show it.
            (None, true) if away.is_none() => { tray = Some(desktop::Tray::start(asked.clone()).await); last = None; }
            (Some(t), false) => { t.stop().await; tray = None; }
            (Some(t), true) if t.missing() && away.is_none() => { *t = desktop::Tray::start(asked.clone()).await; last = None; }
            _ => {}
        }
        if let Some(t) = &tray { t.visible(away.is_none_or(|a| a.elapsed().as_secs() < 10)); }
        // The window, or what waits in its place, has to know whether it can be hidden.
        if shown != desktop::tray_shown() { (shared.repaint)(); }
        if last != Some(now) {
            last = Some(now);
            if let Some(t) = &tray { t.show(now.0, now.1).await; }
            badge.show(now.1).await;
        }
        // Sleeps until something changed, but does all this once a second at most.
        let next = tidy.map_or(look, |t| t.min(look));
        tokio::select! {
            () = shared.stirred.notified() => { tidy.get_or_insert(turn + Duration::from_secs(60)); }
            () = tokio::time::sleep_until(next.into()) => {}
        }
        tokio::time::sleep_until((turn + Duration::from_secs(1)).into()).await;
    }
}

/// The words of an event from its JSON, on one or more lines.
fn event_text(event: &serde_json::Value) -> String {
    let content = &event["content"];
    let content = if content["m.new_content"].is_object() { &content["m.new_content"] } else { content };
    if event["unsigned"].get("redacted_because").is_some() { return "Message deleted".into(); }
    if event["type"] == "m.room.encrypted" { return "Can't decrypt this message".into(); }
    if let Some(question) = content["org.matrix.msc3381.poll.start"]["question"]["org.matrix.msc1767.text"].as_str() { return format!("Poll: {question}"); }
    let body = content["body"].as_str().unwrap_or_default();
    // Older replies repeat what they answer.
    if content["m.relates_to"]["m.in_reply_to"].is_object() && body.starts_with("> ") { return body.lines().skip_while(|l| l.starts_with('>')).collect::<Vec<_>>().join("\n").trim().to_owned(); }
    body.to_owned()
}

/// Runs a request that nothing later depends on, without holding up the rest.
fn background(shared: &Shared, work: impl Future<Output = Result<()>> + Send + 'static) {
    let shared = shared.clone();
    tokio::spawn(async move { if let Err(e) = work.await { tracing::warn!("request failed: {e:#}"); shared.update(|s| s.error = Some(format!("{e:#}"))); } });
}

/// What the user wrote, as formatted text plus a readable plain version.
fn written(text: &str, settings: &crate::settings::Settings, emote: bool) -> RoomMessageEventContentWithoutRelation {
    let mentioned = mentions(text);
    let marked = if settings.view.maths { crate::ui::maths::marked(text) } else { text.to_owned() };
    let needed = settings.markdown || marked != text || text.contains("](https://matrix.to/#/") || text.contains(crate::links::EMOJI);
    let html = needed.then(|| matrix_sdk::ruma::events::room::message::FormattedBody::markdown(&marked)).flatten().map(|f| f.body);
    compose::text(crate::links::readable(text), html, emote).add_mentions(mentioned)
}

/// Names people and the room as mentioned when their address is in the text.
fn mentions(text: &str) -> matrix_sdk::ruma::events::Mentions {
    let words = || text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '@'));
    // Names picked from the list are links to the person.
    let linked = text.split("https://matrix.to/#/").skip(1).filter_map(|l| UserId::parse(l.split([')', '"', '?', ' ']).next()?).ok());
    let mut found = matrix_sdk::ruma::events::Mentions::with_user_ids(words().filter(|w| w.starts_with('@')).filter_map(|w| UserId::parse(w).ok()).chain(linked));
    found.room = words().any(|w| w == "@room");
    found
}

async fn handle(shared: &Shared, session: &mut Option<Session>, command: Command) -> Result<()> {
    match command {
        Command::CancelSignIn => return Ok(()),
        Command::CloseLink => { if let Some(active) = session { active.link = None; } shared.digits.lock().unwrap().take(); shared.update(|s| s.link = None); return Ok(()); }
        Command::ClearUpdate => { shared.update(|s| s.update = None); return Ok(()); }
        Command::FetchTheme(address) => {
            let status = shared.clone();
            background(shared, async move {
                let colours = web::theme(&address).await?;
                let mut settings = status.state.lock().unwrap().settings.clone();
                settings.colours = colours;
                status.then(Command::Configure(settings));
                Ok(())
            });
            return Ok(());
        }
        Command::OpenProfile(name) => return crate::profiles::open(&name),
        Command::ClearError => { shared.update(|s| s.error = None); return Ok(()); }
        Command::SignIn { homeserver, user, password } => {
            shared.update(|s| { s.busy = true; s.error = None; });
            let dir = session::data_dir()?;
            let prepared = session::prepare(&dir, &homeserver).await?;
            prepared.client.matrix_auth().login_username(&user, &password)
                // No refresh token: Synapse deletes it when the password changes, which
                // would end this session a few minutes later.
                .initial_device_display_name("Tessera").send().await.context("sign-in was refused")?;
            return signed_in(shared, session, prepared).await;
        }
        Command::SignInWithBrowser { homeserver, create } => {
            shared.update(|s| { s.busy = true; s.error = None; });
            let prepared = session::prepare(&session::data_dir()?, &homeserver).await?;
            account::browser(&prepared.client, create, None).await?;
            return signed_in(shared, session, prepared).await;
        }
        Command::SignInWithCode(homeserver) => {
            shared.update(|s| { s.busy = true; s.error = None; s.link = Some(Link::Working); });
            let prepared = session::prepare(&session::data_dir()?, &homeserver).await?;
            link::sign_in(&prepared.client, shared).await?;
            shared.update(|s| s.link = None);
            return signed_in(shared, session, prepared).await;
        }
        Command::LinkDigits(number) => { link::digits(shared, number); return Ok(()); }
        Command::LookUp(homeserver) => {
            shared.update(|s| { s.busy = true; s.error = None; s.sign_up = None; });
            let prepared = session::prepare(&session::data_dir()?, &homeserver).await?;
            let way = account::look_up(&prepared.client).await?;
            shared.update(|s| { s.busy = false; s.sign_up = Some(way); });
            return Ok(());
        }
        Command::SignUp { homeserver, user, password, token } => {
            shared.update(|s| { s.busy = true; s.error = None; });
            let prepared = session::prepare(&session::data_dir()?, &homeserver).await?;
            account::register(&prepared.client, &user, &password, &token).await?;
            return signed_in(shared, session, prepared).await;
        }
        Command::Configure(settings) => {
            let dir = session::data_dir()?;
            let before = std::mem::replace(&mut shared.state.lock().unwrap().settings, settings.clone());
            crate::i18n::set(&settings.language);
            if before.autostart != settings.autostart { desktop::set_autostart(settings.autostart).context("couldn't change starting with the computer")?; }
            if before.open_links != settings.open_links { desktop::set_links(settings.open_links).context("couldn't change which app opens links")?; }
            if let Some(call) = &*shared.call.lock().unwrap() { let _ = call.send(Control::Devices(settings.clone())); }
            shared.update(|_| {});
            if session.is_some() && (before.tell_zone != settings.tell_zone || settings.tell_zone && before.view.zone != settings.view.zone) { shared.then(Command::Common(common::Action::Tell { zone: settings.tell_zone })); }
            return crate::settings::save(&dir, &settings).context("couldn't keep the settings");
        }
        Command::SignInAgain(password) => {
            let Some(active) = session.as_ref() else { bail!("sign in first") };
            shared.update(|s| { s.busy = true; s.error = None; });
            let dir = session::data_dir()?;
            session::sign_in_again(&dir, &active.client, &password).await?;
            active.sync.stop().await;
            *session = None;
            let client = session::restore(&dir).await?.context("the saved session is incomplete")?;
            *session = Some(Session::start(client, shared).await?);
            let open = { let mut s = shared.state.lock().unwrap(); (s.locked, s.busy, s.thread) = (false, false, None); std::mem::take(&mut s.timeline).room };
            shared.update(|_| {});
            if !open.is_empty() { shared.then(Command::OpenRoom(open)); }
            return Ok(());
        }
        Command::ClearHistory => { shared.update(|s| s.history = None); return Ok(()); }
        Command::ClearNotice => { shared.update(|s| s.notice = None); return Ok(()); }
        Command::ClearRaw => { shared.update(|s| s.raw = None); return Ok(()); }
        Command::Copied => { shared.update(|s| { s.copy = None; s.notice = Some(crate::i18n::t("Link copied").into()); }); return Ok(()); }
        Command::ClearAsk => { shared.state.lock().unwrap().ask = None; return Ok(()); }
        _ => {}
    }
    let Some(active) = session.as_mut() else { bail!("sign in first") };
    if matches!(command, Command::SignOut) {
        let call = shared.call.lock().unwrap().take();
        if let Some(call) = call {
            let _ = call.send(Control::Leave);
            // The session is needed to tell the others we left.
            let _ = tokio::time::timeout(Duration::from_secs(5), call.closed()).await;
        }
        active.sync.stop().await;
        // What is stored here goes in any case; someone who signs out without a connection expects that.
        let told = tokio::time::timeout(Duration::from_secs(10), active.client.logout()).await.is_ok_and(|r| r.inspect_err(|e| tracing::warn!("sign-out: {e}")).is_ok());
        *session = None;
        session::forget(&session::data_dir()?)?;
        signed_out(shared, (!told).then(|| "You're signed out here, but the server couldn't be told. Remove this session from another one.".into()));
        return Ok(());
    }
    active.handle(shared, command).await
}

fn signed_out(shared: &Shared, error: Option<String>) { shared.update(|s| *s = State { screen: Screen::SignedOut, error, settings: std::mem::take(&mut s.settings), ..State::default() }); }

async fn signed_in(shared: &Shared, session: &mut Option<Session>, mut prepared: session::Prepared) -> Result<()> {
    prepared.save(&session::data_dir()?)?;
    *session = Some(Session::start(prepared.client.clone(), shared).await?);
    shared.update(|s| { s.screen = Screen::Main; s.busy = false; });
    Ok(())
}

impl Session {
    async fn start(client: Client, shared: &Shared) -> Result<Self> {
        let me = Profile {
            user_id: client.user_id().context("no user")?.to_string(),
            device_id: client.device_id().context("no device")?.to_string(),
            homeserver: client.homeserver().to_string(),
            ..Profile::default()
        };
        // Those of an earlier session ended with it.
        shared.update(|s| { s.me = me; s.uploads.clear(); });
        let sync = Arc::new(SyncService::builder(client.clone()).with_offline_mode().build().await?);
        let mut tasks = Vec::new();

        let mut states = sync.state();
        let status = shared.clone();
        let running = sync.clone();
        tasks.push(Task(tokio::spawn(async move {
            let (mut failed, mut in_a_row, mut gone) = (None::<Instant>, 0u32, 0u64);
            while let Some(state) = states.next().await {
                let connection = match state {
                    sync_service::State::Running => Connection::Online,
                    sync_service::State::Idle => Connection::Connecting,
                    _ => Connection::Offline,
                };
                status.change(|s| {
                    let back = connection == Connection::Online && s.connection != connection;
                    // What failed without a connection may work now. That it was gone is only noticed after a while. Others would
                    // fail again, and only flicker in the meantime.
                    if back { s.pictures.retain(|_, p| !matches!(p, Picture::Failed(at) if *at + 60_000 >= gone)); }
                    if connection != Connection::Online && s.connection == Connection::Online { gone = millis(); }
                    std::mem::replace(&mut s.connection, connection) != connection
                });
                if matches!(state, sync_service::State::Running | sync_service::State::Idle) { continue; }
                // The sync service starts again as soon as the server can be reached at
                // all, so a sync that keeps failing would be repeated without a pause.
                in_a_row = if failed.is_some_and(|f| f.elapsed() < Duration::from_secs(60)) { in_a_row + 1 } else { 0 };
                failed = Some(Instant::now());
                if in_a_row > 2 || matches!(state, sync_service::State::Error(_) | sync_service::State::Terminated) {
                    running.stop().await;
                    tokio::time::sleep(Duration::from_secs(5 << in_a_row.saturating_sub(2).min(4))).await;
                    running.start().await;
                }
            }
        })));

        // Reads three months of every room for the search. That can be hundreds of megabytes and keeps the store
        // busy, so it only happens while nobody uses the window, and stops as soon as someone does.
        // It always goes through all rooms, so it is remembered when that was done, and waits longer each time it was stopped.
        let (reader, status, mut pause) = (client.clone(), shared.clone(), if shared.silent { 1 } else { 30 });
        tasks.push(Task(tokio::spawn(async move {
            const DONE: &[u8] = b"tessera.history-read";
            const DAY: u64 = 24 * 60 * 60 * 1000;
            let mut focus = status.focus.subscribe();
            loop {
                let done = reader.state_store().get_custom_value(DONE).await.ok().flatten().and_then(|at| Some(u64::from_le_bytes(at.try_into().ok()?)));
                // A clock that was wrong then doesn't put it off forever.
                let left = done.map_or(0, |at| (at + DAY).saturating_sub(millis())).min(DAY);
                // In parts, as time doesn't pass here while the computer sleeps.
                if left > 0 { tokio::time::sleep(Duration::from_millis(left.min(DAY / 24))).await; continue; }
                used(&mut focus, false).await;
                tokio::select! { () = tokio::time::sleep(Duration::from_secs(pause)) => {} () = used(&mut focus, true) => continue }
                let whole = match reader.event_cache() {
                    None => false,
                    Some(cache) => tokio::select! {
                        () = cache.run_search_backfill(matrix_sdk::event_cache::SearchBackfillStrategy::Foreground) => status.state.lock().unwrap().connection == Connection::Online,
                        // What was read so far is kept.
                        () = used(&mut focus, true) => false,
                    },
                };
                if whole && let Err(e) = reader.state_store().set_custom_value_no_read(DONE, millis().to_le_bytes().to_vec()).await { tracing::warn!("couldn't note that the history was read: {e}"); }
                pause = (pause * 4).min(60 * 60);
            }
        })));

        let mut changes = client.subscribe_to_session_changes();
        let (owner, status, running) = (client.clone(), shared.clone(), sync.clone());
        tasks.push(Task(tokio::spawn(async move {
            loop {
                // Missing some of them is no reason to stop listening.
                let change = match changes.recv().await { Ok(change) => change, Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue, Err(_) => break };
                match change {
                    SessionChange::TokensRefreshed => {
                        if let Err(e) = session::data_dir().and_then(|d| session::update_tokens(&d, &owner)) {
                            tracing::error!("could not save refreshed tokens: {e:#}");
                        }
                    }
                    // A soft logout leaves the keys usable once the user signs in again.
                    SessionChange::UnknownToken(data) if data.soft_logout => {
                        status.update(|s| s.locked = true);
                        running.stop().await;
                    }
                    SessionChange::UnknownToken(_) => status.over.notify_one(),
                }
            }
        })));

        let (owner, status) = (client.clone(), shared.clone());
        tasks.push(Task(tokio::spawn(async move {
            if let Ok(p) = owner.account().fetch_user_profile().await {
                let field = |k: &str| p.get(k).and_then(|v| v.as_str()).map(str::to_owned);
                let (name, avatar) = (field("displayname").unwrap_or_default(), field("avatar_url"));
                status.update(|s| { s.me.name = name; s.me.avatar = avatar; });
            }
        })));

        // Room info changes in bursts during sync, so rebuild at most 5 times a second, and less often if there
        // are so many rooms that it takes long.
        let (owner, status) = (client.clone(), shared.clone());
        tasks.push(Task(tokio::spawn(async move {
            use tokio::sync::broadcast::error::{RecvError, TryRecvError};
            let mut updates = owner.room_info_notable_update_receiver();
            let (mut slow, mut language, mut fresh) = (Slow::new(), String::new(), Instant::now());
            let mut watched = HashSet::new();
            let turns = Arc::new(tokio::sync::Semaphore::new(4));
            loop {
                // Without this, only rooms that were opened get a preview and a time.
                // Not available until the first sync has begun.
                if let Some(latest) = owner.latest_events().await {
                    for room in owner.joined_rooms() {
                        if !watched.insert(room.room_id().to_owned()) { continue; }
                        if let Err(e) = latest.listen_to_room(room.room_id()).await { tracing::warn!("no preview for a room: {e}"); }
                        let turns = turns.clone();
                        tokio::spawn(async move {
                            let _turn = turns.acquire().await;
                            if let Err(e) = find_preview(&room).await { tracing::info!("no history for a preview: {e}"); }
                        });
                    }
                }
                let begun = Instant::now();
                // Some of it is kept as text in the user's language.
                let wanted = status.state.lock().unwrap().settings.language.clone();
                // And a person can get another picture without any news about the room.
                if wanted != language || fresh.elapsed() > Duration::from_secs(60) { language = wanted; fresh = Instant::now(); slow.clear(); }
                let (rooms, children) = room_rows(&owner, &mut slow).await;
                let pause = (begun.elapsed() * 4).clamp(Duration::from_millis(200), Duration::from_secs(2));
                status.change(|s| {
                    if s.rooms == rooms && s.space_children == children { return false; }
                    (s.rooms, s.space_children) = (rooms, children);
                    status.people.send_replace(());
                    true
                });
                match updates.recv().await {
                    Ok(update) => { slow.remove(&update.room_id); }
                    // Too many to know which ones.
                    Err(RecvError::Lagged(_)) => slow.clear(),
                    Err(RecvError::Closed) => break,
                }
                tokio::time::sleep(pause).await;
                loop { match updates.try_recv() {
                    Ok(update) => { slow.remove(&update.room_id); }
                    Err(TryRecvError::Lagged(_)) => slow.clear(),
                    Err(_) => break,
                } }
            }
        })));

        let active = security::Active::default();
        tasks.extend(security::watch(&client, shared, &active));
        tasks.push(common::watch(&client, shared));
        tasks.push(Task(tokio::spawn(people::around(client.clone(), shared.clone()))));
        tasks.push(Task(tokio::spawn(people::tell(client.clone(), shared.clone()))));
        tasks.push(Task(tokio::spawn(people::verified(client.clone(), shared.clone()))));
        tasks.push(Task(tokio::spawn(threads::watch(client.clone(), shared.clone()))));
        client.register_notification_handler({ let shared = shared.clone(); move |n, room, _| notify(shared.clone(), n, room) }).await;
        client.add_event_handler({ let shared = shared.clone(); move |event: matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnySyncTimelineEvent>, room: Room| {
            let shared = shared.clone();
            engine::opened(room.clone(), event, move |event| rung(shared, event, room))
        } });

        sync.start().await;
        Ok(Self { client, sync, room: None, thread: None, player: Arc::default(), recorder: None, widget: None, link: None, preview: Default::default(), active, uploads: Default::default(), _tasks: tasks })
    }

    /// Makes sure that no other call is running.
    async fn free(&mut self, shared: &Shared) -> Result<()> {
        // The call opens the camera itself.
        self.preview.release().await;
        shared.change(|s| !matches!(std::mem::take(&mut s.preview), Preview::Off));
        let old = shared.call.lock().unwrap().clone();
        let Some(old) = old.filter(|c| !c.is_closed()) else { return Ok(()) };
        // One that only says goodbye is over in a moment.
        let ending = shared.state.lock().unwrap().call.is_none();
        if !ending || tokio::time::timeout(Duration::from_secs(8), old.closed()).await.is_err() { bail!("leave the current call first"); }
        Ok(())
    }

    fn room(&self, id: &str) -> Result<Room> {
        self.client.get_room(&RoomId::parse(id)?).context("that room isn't available")
    }

    fn open(&self, thread: bool) -> Result<&Arc<SdkTimeline>> {
        let open = if thread { &self.thread } else { &self.room };
        Ok(&open.as_ref().context("no conversation is open")?.timeline)
    }

    /// Opens a room at its newest message, or around an older one.
    async fn open_room(&mut self, shared: &Shared, id: &str, focus: Option<String>) -> Result<()> {
        let room = self.room(id)?;
        (self.room, self.thread) = (None, None);
        let draft = room.load_composer_draft(None).await.ok().flatten().map(|d| d.plain_text);
        shared.update(|s| {
            s.changed.clear();
            // The same room at another place keeps what is known about it.
            if s.timeline.room != id { s.pinned.clear(); s.calls.clear(); s.members.clear(); }
            s.timeline = Timeline { room: id.to_owned(), loading: true, focus: focus.clone(), draft, ..Timeline::default() };
            s.thread = None;
        });
        if room.state() != RoomState::Joined {
            shared.update(|s| s.timeline.loading = false);
            return Ok(());
        }
        self.sync.room_list_service().set_room_subscriptions(&[room.room_id()]).await;
        let at = focus.map(EventId::parse).transpose()?;
        let mut open = follow(shared, &room, at.map_or(Place::Room, Place::At)).await?;
        let (status, target, shown) = (shared.clone(), room.clone(), open.timeline.clone());
        let mut updates = target.subscribe_to_updates();
        open._tasks.push(Task(tokio::spawn(async move {
            // The server only sends the people it thinks are needed. Without the others, older messages have no names and faces.
            shown.fetch_members().await;
            loop {
                match target.members(RoomMemberships::ACTIVE).await {
                    Ok(list) => {
                        let mut members: Vec<_> = list.iter().map(rooms::row).collect();
                        members.sort_by_cached_key(|m| (m.invited, std::cmp::Reverse(m.power), m.name.to_lowercase()));
                        status.change(|s| { let new = s.members != members; s.members = members; new });
                        status.people.send_replace(());
                    }
                    Err(e) => tracing::warn!("could not load members: {e}"),
                }
                loop {
                    match updates.recv().await {
                        Ok(update) if !people_changed(&update) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                        _ => break,
                    }
                }
                // Busy rooms change often; the list doesn't have to follow every time.
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
        })));
        open._tasks.push(Task(tokio::spawn(security::identities(room.clone(), shared.clone()))));
        { let (status, room) = (shared.clone(), room.clone()); open._tasks.push(Task(tokio::spawn(async move { if let Some(ms) = rooms::keeps(&room).await { status.update(|s| if s.timeline.room == room.room_id().as_str() { s.timeline.keep_ms = Some(ms); }); } }))); }
        open._tasks.push(Task(tokio::spawn(calls::watch(room.clone(), shared.clone()))));
        open._tasks.push(Task(tokio::spawn(pins(room.clone(), shared.clone()))));
        let status = shared.clone();
        let (guard, mut typing) = room.subscribe_to_typing_notifications();
        open._tasks.push(Task(tokio::spawn(async move {
            let _guard = guard;
            while let Ok(users) = typing.recv().await {
                let mut names = Vec::new();
                for user in users {
                    let member = room.get_member_no_sync(&user).await.ok().flatten();
                    names.push(member.map_or_else(|| user.to_string(), |m| m.name().to_owned()));
                }
                status.change(|s| { let new = s.timeline.typing != names; s.timeline.typing = names; new });
            }
        })));
        self.room = Some(open);
        Ok(())
    }

    async fn handle(&mut self, shared: &Shared, command: Command) -> Result<()> {
        match command {
            Command::OpenRoom(id) => self.open_room(shared, &id, None).await?,
            Command::OpenAt { room, event_id } => self.open_room(shared, &room, Some(event_id)).await?,
            Command::OpenDate { room, ms } => { let id = rooms::at_date(&self.room(&room)?, ms).await?; self.open_room(shared, &room, Some(id)).await?; }
            Command::OpenThread(root) => {
                let room = self.open(false)?.room().clone();
                self.thread = None;
                shared.update(|s| s.thread = Some((root.clone(), Timeline { room: room.room_id().to_string(), loading: true, ..Timeline::default() })));
                self.thread = Some(follow(shared, &room, Place::Thread(EventId::parse(&root)?)).await?);
            }
            Command::CloseThread => { self.thread = None; shared.update(|s| s.thread = None); }
            Command::LoadOlder { thread } => {
                let timeline = self.open(thread)?.clone();
                let mut free = false;
                // Not twice at the same time.
                shared.change(|s| { if let Some(view) = if thread { s.thread.as_mut().map(|t| &mut t.1) } else { Some(&mut s.timeline) } { free = !std::mem::replace(&mut view.loading, true); } free });
                if free { older(shared.clone(), timeline, thread); }
            }
            Command::Send { text, reply_to, thread } => {
                let timeline = self.open(thread)?;
                let settings = shared.state.lock().unwrap().settings.clone();
                match reply_to {
                    Some(id) => { timeline.send_reply(written(&text, &settings, false), EventId::parse(id)?).await?; }
                    None => { timeline.send(RoomMessageEventContent::from(written(&text, &settings, false)).into()).await?; }
                }
            }
            Command::Edit { event_id, text, thread } => {
                let id = TimelineEventItemId::EventId(EventId::parse(event_id)?);
                let settings = shared.state.lock().unwrap().settings.clone();
                self.open(thread)?.edit(&id, EditedContent::RoomMessage(written(&text, &settings, false))).await?;
            }
            Command::Compose { action: action @ (compose::Action::File { .. } | compose::Action::Voice { .. }), reply_to, thread } => self.upload(shared, action, reply_to.map(EventId::parse).transpose()?, thread).await?,
            Command::StopUpload(id) => self.uploads.stop(shared, id),
            Command::RetryUpload(id) => self.uploads.again(shared, id),
            Command::Compose { action, reply_to, thread } => {
                let open = Open { timeline: self.open(thread)?.clone(), _tasks: Vec::new() };
                let reply = reply_to.map(EventId::parse).transpose()?;
                background(shared, async move { compose::send(&open, action, reply).await });
            }
            Command::React { event_id, key, thread } => { self.open(thread)?.toggle_reaction(&TimelineEventItemId::EventId(EventId::parse(event_id)?), &key).await?; }
            Command::Delete { event_id, thread } => { let (timeline, id) = (self.open(thread)?.clone(), EventId::parse(event_id)?); background(shared, async move { Ok(timeline.redact(&TimelineEventItemId::EventId(id), None).await?) }); }
            Command::Vote { event_id, answers, thread } => {
                let content = UnstablePollResponseEventContent::new(answers, EventId::parse(event_id)?);
                self.open(thread)?.send(content.into()).await?;
            }
            Command::Pin { event_id, pinned } => {
                let (room, id) = (self.open(false)?.room().clone(), EventId::parse(event_id)?);
                background(shared, async move { if pinned { room.pin_event(&id).await?; } else { room.unpin_event(&id).await?; } Ok(()) });
            }
            Command::MarkRead { thread } => {
                let timeline = self.open(thread)?.clone();
                let public = shared.state.lock().unwrap().settings.send_receipts;
                background(shared, async move { timeline.mark_as_read(if public { ReceiptType::Read } else { ReceiptType::ReadPrivate }).await?; Ok(()) });
            }
            Command::DeclineCall => {
                let Some(ring) = shared.state.lock().unwrap().ringing.take() else { return Ok(()) };
                let room = self.room(&ring.room)?;
                if ring.direct { let id = ring.event_id; shared.offer.lock().unwrap().take(); background(shared, async move { legacy::reject(&room, &id).await }); return Ok(()); }
                let content = serde_json::json!({ "m.relates_to": { "rel_type": "m.reference", "event_id": ring.event_id } });
                background(shared, async move { room.send_raw(DECLINE_EVENT, content).await?; Ok(()) });
            }
            Command::Typing(on) => if shared.state.lock().unwrap().settings.send_typing { let room = self.open(false)?.room().clone(); background(shared, async move { Ok(room.typing_notice(on).await?) }); }
            Command::Join(target) => {
                let (client, status) = (self.client.clone(), shared.clone());
                background(shared, async move {
                    let joined = match RoomId::parse(&target).ok().and_then(|id| client.get_room(&id)) {
                        Some(room) => { room.join().await?; room }
                        None => client.join_room_by_id_or_alias(target.as_str().try_into()?, &[]).await?,
                    };
                    status.then(Command::OpenRoom(joined.room_id().to_string()));
                    Ok(())
                });
            }
            Command::Leave(id) => { let (room, status) = (self.room(&id)?, shared.clone()); background(shared, async move { room.leave().await?; status.then(Command::CloseRoom(id)); Ok(()) }); }
            Command::CloseRoom(id) => if shared.state.lock().unwrap().timeline.room == id {
                (self.room, self.thread) = (None, None);
                shared.update(|s| { s.timeline = Timeline::default(); s.thread = None; });
            },
            Command::Favourite { room, on } => { let room = self.room(&room)?; background(shared, async move { room.set_is_favourite(on, None).await?; Ok(()) }); }
            Command::LowPriority { room, on } => { let room = self.room(&room)?; background(shared, async move { room.set_is_low_priority(on, None).await?; Ok(()) }); }
            Command::MarkUnread { room, on } => { let room = self.room(&room)?; background(shared, async move { room.set_unread_flag(on).await?; Ok(()) }); }
            Command::Invite { room, user } => {
                let (target, user, status) = (self.room(&room)?, UserId::parse(user)?, shared.clone());
                background(shared, async move {
                    // Most often a typing mistake; the message would wait for nobody.
                    if let Err(e) = target.client().account().fetch_user_profile_of(&user).await && e.as_client_api_error().is_some_and(|e| e.status_code.as_u16() == 404) { status.update(|s| s.unsure = Some((room, user.to_string()))); return Ok(()); }
                    target.invite_user_by_id(&user).await?;
                    Ok(())
                });
            }
            Command::InviteAnyway(yes) => {
                let asked = shared.state.lock().unwrap().unsure.clone();
                shared.update(|s| s.unsure = None);
                if yes && let Some((room, user)) = asked { let (room, user) = (self.room(&room)?, UserId::parse(user)?); background(shared, async move { room.invite_user_by_id(&user).await?; Ok(()) }); }
            }
            Command::AskZone(user) => { let (client, status, id) = (self.client.clone(), shared.clone(), UserId::parse(&user)?); background(shared, async move { let zone = common::zone_of(&client, &id).await; status.update(|s| { match zone { Some(zone) => s.zones.insert(user, zone), None => s.zones.remove(&user) }; }); Ok(()) }); }
            Command::Kick { room, user, reason } => { let (room, user) = (self.room(&room)?, UserId::parse(user)?); background(shared, async move { room.kick_user(&user, (!reason.is_empty()).then_some(&*reason)).await?; Ok(()) }); }
            Command::Ban { room, user, reason } => { let (room, user) = (self.room(&room)?, UserId::parse(user)?); background(shared, async move { room.ban_user(&user, (!reason.is_empty()).then_some(&*reason)).await?; Ok(()) }); }
            Command::CreateRoom { name, topic, encrypted, public, space, video } => {
                let mut request = create_room::Request::new();
                request.name = Some(name);
                request.topic = (!topic.is_empty()).then_some(topic);
                request.preset = Some(if public { create_room::RoomPreset::PublicChat } else { create_room::RoomPreset::PrivateChat });
                if space {
                    let mut creation = create_room::CreationContent::new();
                    creation.room_type = Some(matrix_sdk::ruma::room::RoomType::Space);
                    request.creation_content = Some(matrix_sdk::ruma::serde::Raw::new(&creation)?);
                }
                if video {
                    let mut creation = create_room::CreationContent::new();
                    creation.room_type = Some(VIDEO_ROOMS[0].into());
                    request.creation_content = Some(matrix_sdk::ruma::serde::Raw::new(&creation)?);
                }
                // From the first moment, so that nothing can be said before it.
                if encrypted && !space { request.initial_state = vec![matrix_sdk::ruma::serde::Raw::new(&serde_json::json!({ "type": "m.room.encryption", "state_key": "", "content": { "algorithm": "m.megolm.v1.aes-sha2" } }))?.cast_unchecked()]; }
                let (client, status) = (self.client.clone(), shared.clone());
                background(shared, async move {
                    let room = client.create_room(request).await?;
                    if space { return Ok(()); }
                    status.then(Command::OpenRoom(room.room_id().to_string()));
                    allow_calls(&room).await
                });
            }
            Command::StartDirect(user) => {
                let user = UserId::parse(user)?;
                let (client, status) = (self.client.clone(), shared.clone());
                background(shared, async move {
                    let room = match client.get_dm_room(&user) { Some(room) => room, None => client.create_dm(&user).await? };
                    status.then(Command::OpenRoom(room.room_id().to_string()));
                    Ok(())
                });
            }
            Command::StartCall { room, video } => {
                self.free(shared).await?;
                shared.update(|s| s.ringing = None);
                let settings = shared.state.lock().unwrap().settings.clone();
                *shared.call.lock().unwrap() = Some(engine::start(self.client.clone(), self.room(&room)?, video, (shared.input)(), settings, shown(shared)));
            }
            Command::StartDirectCall { room, video } => {
                self.free(shared).await?;
                let room = self.room(&room)?;
                // Everyone in the room would be called at once.
                if room.joined_members_count() != 2 { bail!("direct calls only work between two people"); }
                let settings = shared.state.lock().unwrap().settings.clone();
                *shared.call.lock().unwrap() = Some(legacy::start(self.client.clone(), room, shared.line.clone(), None, video, (shared.input)(), settings, shown(shared)));
            }
            Command::AnswerDirectCall => {
                self.free(shared).await?;
                shared.update(|s| s.ringing = None);
                let offer = shared.offer.lock().unwrap().take().context("the call is over")?;
                let settings = shared.state.lock().unwrap().settings.clone();
                *shared.call.lock().unwrap() = Some(legacy::start(self.client.clone(), self.room(&offer.room)?, shared.line.clone(), Some(offer.clone()), offer.video, (shared.input)(), settings, shown(shared)));
            }
            Command::Preview(true) => {
                let (status, settings) = (shared.clone(), shared.state.lock().unwrap().settings.clone());
                self.preview.start(&settings, shared.silent, move |live, seen| status.change(|s| {
                    if !live.load(std::sync::atomic::Ordering::Relaxed) { return false; }
                    s.preview = match seen { Ok(frame) => Preview::Seen(frame), Err(reason) => { tracing::info!("no picture of the camera: {reason}"); Preview::Failed(reason) } };
                    true
                }));
            }
            Command::Preview(false) => { self.preview.stop(); shared.change(|s| !matches!(std::mem::take(&mut s.preview), Preview::Off)); }
            Command::FindDevices => if !shared.silent { let status = shared.clone(); background(shared, async move { let found = tokio::task::spawn_blocking(engine::hardware).await?; status.update(|s| s.hardware = found); Ok(()) }); },
            Command::Knock { room, reason } => {
                let (client, status, room) = (self.client.clone(), shared.clone(), matrix_sdk::ruma::OwnedRoomOrAliasId::try_from(room)?);
                background(shared, async move {
                    client.knock(room, (!reason.is_empty()).then_some(reason), Vec::new()).await.context("couldn't ask to join")?;
                    status.update(|s| s.notice = Some(crate::i18n::t("You asked to join. Someone in the room has to let you in.").into()));
                    Ok(())
                });
            }
            Command::OpenWidget { room, widget } => { self.widget = None; self.widget = Some(Task(tokio::spawn(widgets::run(self.room(&room)?, widget, shared.clone())))); }
            Command::AnswerWidget(yes) => { shared.update(|s| s.widget_ask = None); shared.widget.give(yes); }
            Command::Verify(user) => { let (active, client, status) = (self.active.clone(), self.client.clone(), shared.clone()); background(shared, async move { active.request(&client, user, &status).await }); }
            Command::VerifySession(id) => { let (active, client, status) = (self.active.clone(), self.client.clone(), shared.clone()); background(shared, async move { active.request_session(&client, &id, &status).await }); }
            Command::ShareSignIn => {
                let (client, status) = (self.client.clone(), shared.clone());
                self.link = Some(Task(tokio::spawn(async move { if let Err(e) = link::share(&client, &status).await { tracing::warn!("signing in another device: {e:#}"); status.update(|s| { s.link = None; s.error = Some(format!("{e:#}")); }); } })));
            }
            Command::CompareInstead => { let active = self.active.clone(); background(shared, async move { active.compare_instead().await }); }
            Command::AcceptSessions => security::accept_sessions(&self.client, shared).await?,
            Command::AcceptIdentity(user) => security::accept_identity(&self.client, &user).await?,
            Command::AcceptVerification => { let (active, status) = (self.active.clone(), shared.clone()); background(shared, async move { active.accept(&status).await }); }
            Command::CompareResult(matches) => { let active = self.active.clone(); background(shared, async move { active.answer(matches).await }); }
            Command::CloseVerification => { let (active, status) = (self.active.clone(), shared.clone()); background(shared, async move { active.close(&status).await }); }
            Command::Draft { room, text } => {
                let room = self.room(&room)?;
                // Kept in the encrypted store, like messages.
                if text.trim().is_empty() { room.clear_composer_draft(None).await?; }
                else { room.save_composer_draft(ComposerDraft { plain_text: text, html_text: None, draft_type: ComposerDraftType::NewMessage, attachments: Vec::new() }, None).await?; }
            }
            Command::ShowHistory(id) => { let (room, status) = (self.open(false)?.room().clone(), shared.clone()); background(shared, async move { let found = versions(&room, &id).await?; status.update(|s| s.history = Some(found)); Ok(()) }); }
            Command::LoadMoving(source) => {
                let (client, status) = (self.client.clone(), shared.clone());
                if shared.state.lock().unwrap().moving.iter().any(|m| m.0 == source) { return Ok(()); }
                shared.update(|s| { if s.moving.len() >= 16 { s.moving.remove(0); } s.moving.push((source.clone(), None)); });
                tokio::spawn(async move { if let Err(e) = pictures::moving(&client, &status, &source).await { tracing::info!("no animation: {e:#}"); } });
            }
            Command::CreateRecoveryKey => {
                let (client, status) = (self.client.clone(), shared.clone());
                background(shared, async move {
                    let recovery = client.encryption().recovery();
                    // Replacing an existing key keeps the backup it protects.
                    let key = if recovery.state() == matrix_sdk::encryption::recovery::RecoveryState::Enabled { recovery.reset_key().await? } else { recovery.enable().await? };
                    status.update(|s| s.new_recovery_key = Some(key));
                    Ok(())
                });
            }
            Command::DismissRecoveryKey => shared.update(|s| s.new_recovery_key = None),
            Command::Recover(key) => { let client = self.client.clone(); background(shared, async move { client.encryption().recovery().recover(key.trim()).await.context("that recovery key didn't work") }); }
            Command::LoadPicture { source, size } => pictures::load(self.client.clone(), shared.clone(), source, size),
            Command::Save { source, path } => {
                let (client, status) = (self.client.clone(), shared.clone());
                tokio::spawn(async move {
                    let saved = async {
                        let request = MediaRequestParameters { source: pictures::source(&source)?, format: MediaFormat::File };
                        tokio::fs::write(&path, client.media().get_media_content(&request, true).await?).await?;
                        desktop::from_outside(&path);
                        Ok::<_, anyhow::Error>(())
                    }.await;
                    if let Err(e) = saved { status.update(|s| s.error = Some(format!("Couldn't save the file: {e:#}"))); }
                });
            }
            Command::Common(action) => { let (client, status) = (self.client.clone(), shared.clone()); background(shared, async move { common::act(&client, &status, action).await }); }
            Command::Account(action) => account::act(&self.client, shared, action),
            Command::Room { room, action } => rooms::act(self.room(&room)?, shared, action),
            Command::LoadNewer => {
                let (timeline, status) = (self.open(false)?.clone(), shared.clone());
                background(shared, async move {
                    // At the end of the past the live conversation takes over.
                    if timeline.paginate_forwards(40).await? { status.update(|s| s.timeline.at_end = true); }
                    Ok(())
                });
            }
            Command::Search { query, room } => { let (client, status) = (self.client.clone(), shared.clone()); background(shared, async move { find::messages(&client, &status, query, room).await }); }
            Command::FindPeople(term) => { let (client, status) = (self.client.clone(), shared.clone()); background(shared, async move { find::people(&client, &status, term).await }); }
            Command::PreviewLink(url) => {
                let (client, status) = (self.client.clone(), shared.clone());
                tokio::spawn(async move { if let Err(e) = find::link(&client, &status, url).await { tracing::info!("no preview: {e:#}"); } });
            }
            Command::LoadStickers => {
                let (room, status) = (self.open(false)?.room().clone(), shared.clone());
                background(shared, async move { let found = compose::stickers(&room).await?; status.update(|s| s.stickers = found); Ok(()) });
            }
            Command::UsedEmoji(emoji) => {
                let (client, status) = (self.client.clone(), shared.clone());
                tokio::spawn(async move {
                    if !emoji.is_empty() && let Err(e) = client.account().add_recent_emoji(&emoji).await { tracing::info!("couldn't remember an emoji: {e}"); }
                    if let Ok(found) = client.account().get_recent_emojis(false).await { status.update(|s| s.recent_emoji = found.into_iter().map(|e| e.0).collect()); }
                });
            }
            Command::CloseReading => shared.update(|s| s.reading = None),
            Command::Read { media, page } => {
                let pages = shared.state.lock().unwrap().reading.as_ref().filter(|r| r.media.source == media.source).map_or(0, |r| r.pages);
                shared.update(|s| s.reading = Some(Reading { media: media.clone(), page, pages, picture: None, failed: None }));
                let (client, status) = (self.client.clone(), shared.clone());
                tokio::spawn(async move {
                    let drawn = async {
                        let request = MediaRequestParameters { source: pictures::source(&media.source)?, format: MediaFormat::File };
                        crate::pdf::page(client.media().get_media_content(&request, true).await?, page).await
                    }.await;
                    status.update(|s| if let Some(open) = s.reading.as_mut().filter(|r| r.media.source == media.source && r.page == page) { match drawn {
                        Ok(p) => { open.pages = p.pages; open.picture = Some(Arc::new(Frame::new(rand::random(), p.width, p.height, p.pixels))); }
                        Err(e) => open.failed = Some(format!("{e:#}")),
                    } });
                });
            }
            Command::Play(_) | Command::PlaySilently(_) => {
                let quiet = matches!(command, Command::PlaySilently(_));
                let (Command::Play(wanted) | Command::PlaySilently(wanted)) = command else { return Ok(()) };
                let turn = self.player.lock().unwrap().next();
                shared.update(|s| s.playback = Some(Playback { source: wanted.source.clone(), length_ms: wanted.duration_ms, speed: 1.0, ..Playback::default() }));
                let (client, status, playing) = (self.client.clone(), shared.clone(), self.player.clone());
                background(shared, async move {
                    let copy = new_copy("")?;
                    let fetched = async {
                        let request = MediaRequestParameters { source: pictures::source(&wanted.source)?, format: MediaFormat::File };
                        write_private(&copy, &client.media().get_media_content(&request, true).await?).await
                    }.await;
                    let mut playing = playing.lock().unwrap();
                    // Something else was started in the meantime.
                    if playing.turn != turn { let _ = std::fs::remove_file(copy); return Ok(()); }
                    if let Err(e) = fetched { let _ = std::fs::remove_file(copy); status.update(|s| s.playback = None); return Err(e); }
                    let silent = status.silent || quiet;
                    playing.player = Some(media::play(copy, wanted.source, silent, Arc::new(move |now, error| status.update(|s| { s.playback = now; if error.is_some() { s.error = error; } }))));
                    Ok(())
                });
            }
            Command::Playing(order) => {
                let mut playing = self.player.lock().unwrap();
                match (&playing.player, order) {
                    (Some(player), order) => player.send(match order { Order::Pause(on) => media::Order::Pause(on), Order::Seek(ms) => media::Order::Seek(ms), Order::Speed(s) => media::Order::Speed(s), Order::Stop => media::Order::Stop }),
                    // Still being fetched.
                    (None, Order::Stop) => { playing.next(); shared.update(|s| s.playback = None); }
                    _ => {}
                }
            }
            Command::Record => {
                self.player.lock().unwrap().next();
                let status = shared.clone();
                let started = millis();
                self.recorder = Some(media::record(new_copy(".ogg")?, started, shared.silent, Arc::new(move |now| status.update(|s| if s.recording.is_some() { s.recording = Some(now); })))?);
                shared.update(|s| s.recording = Some(Recording { started_ms: started, levels: Vec::new() }));
            }
            Command::FinishRecording { send, reply_to, thread } => {
                shared.update(|s| s.recording = None);
                let Some(recorder) = self.recorder.take() else { return Ok(()) };
                if send {
                    let (path, length_ms, levels) = tokio::task::spawn_blocking(move || recorder.finish()).await??;
                    if length_ms < 300 { let _ = std::fs::remove_file(path); return Ok(()); }
                    Box::pin(self.handle(shared, Command::Compose { action: compose::Action::Voice { path, length_ms, levels }, reply_to, thread })).await?;
                }
            }
            Command::AllowCalls(id) => { let room = self.room(&id)?; background(shared, async move { allow_calls(&room).await }); }
            Command::Browse { query, server } => {
                use matrix_sdk::ruma::{ServerName, api::client::directory::get_public_rooms_filtered::v3::Request, directory::Filter};
                let mut request = Request::new();
                request.limit = Some(50u32.into());
                if !server.is_empty() { request.server = Some(ServerName::parse(server)?); }
                let mut filter = Filter::new();
                filter.generic_search_term = (!query.is_empty()).then_some(query);
                request.filter = filter;
                let (client, status) = (self.client.clone(), shared.clone());
                background(shared, async move {
                let found = client.public_rooms_filtered(request).await?;
                let all = status.state.lock().unwrap().settings.nsfw;
                let listed = found.chunk.into_iter().filter(|r| all || !adult(r.name.as_deref().unwrap_or_default()) && !adult(r.topic.as_deref().unwrap_or_default())).map(|r| {
                    let address = r.canonical_alias.map_or_else(|| r.room_id.to_string(), |a| a.to_string());
                    Listed { name: r.name.unwrap_or_else(|| address.clone()), topic: r.topic.unwrap_or_default(), members: r.num_joined_members.into(), joined: client.get_room(&r.room_id).is_some_and(|r| r.state() == RoomState::Joined), space: false, address }
                }).collect();
                status.update(|s| s.directory = listed);
                Ok(())
                });
            }
            Command::SetNotify { room, level } => {
                use matrix_sdk::notification_settings::RoomNotificationMode as Mode;
                let mode = level.map(|l| match l { Notify::All => Mode::AllMessages, Notify::Mentions => Mode::MentionsAndKeywordsOnly, Notify::Nothing => Mode::Mute });
                let (target, client, status) = (self.room(&room)?, self.client.clone(), shared.clone());
                background(shared, async move {
                let rules = client.notification_settings().await;
                match mode { Some(mode) => rules.set_room_notification_mode(target.room_id(), mode).await?, None => { rules.delete_user_defined_room_rules(target.room_id()).await?; target.clear_user_defined_notification_mode(); } }
                status.update(|s| if let Some(r) = s.rooms.iter_mut().find(|r| r.id == room) { r.notify = level; r.muted = level == Some(Notify::Nothing); });
                Ok(())
                });
            }
            Command::SetRoomName { room, name } => { let room = self.room(&room)?; background(shared, async move { room.set_name(name).await?; Ok(()) }); }
            Command::SetRoomTopic { room, topic } => { let room = self.room(&room)?; background(shared, async move { room.set_room_topic(&topic).await?; Ok(()) }); }
            Command::SetDisplayName(name) => {
                let (client, status) = (self.client.clone(), shared.clone());
                background(shared, async move { client.account().set_display_name(Some(&name)).await?; status.update(|s| s.me.name = name); Ok(()) });
            }
            // They got here because the call only begins now.
            command @ (Command::MuteMicrophone(_) | Command::Camera(_) | Command::ShareScreen(_) | Command::ShareFrom(_) | Command::RaiseHand(_) | Command::CallReaction(_) | Command::CallView(_) | Command::Silence { .. } | Command::HideScreen { .. } | Command::Loudness { .. } | Command::Deafen(_) | Command::HoldCall(_) | Command::LeaveCall) =>
                if let (Some(call), Ok(control)) = (&*shared.call.lock().unwrap(), control(command)) { let _ = call.send(control); },
            Command::SignIn { .. } | Command::SignInAgain(_) | Command::ClearHistory | Command::SignUp { .. } | Command::LookUp(_) | Command::Configure(_) | Command::ClearNotice | Command::ClearRaw | Command::ClearAsk | Command::Copied | Command::SignInWithBrowser { .. } | Command::SignInWithCode(_) | Command::OpenProfile(_) | Command::FetchTheme(_) | Command::ClearUpdate | Command::LinkDigits(_) | Command::CloseLink | Command::CancelSignIn | Command::SignOut | Command::ClearError => unreachable!("handled before"),
        }
        Ok(())
    }
}

/// Whether a public room says that it isn't for everyone.
fn adult(text: &str) -> bool { text.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "nsfw" | "18" | "porn" | "xxx" | "hentai")) }

/// What rooms that are all about their call say they are.
const VIDEO_ROOMS: [&str; 2] = ["org.matrix.msc3417.call", "io.element.video"];

/// Loads the pinned messages, once there are any. Later changes are followed by the timeline itself.
async fn pins(room: Room, shared: Shared) {
    let mut news = Box::pin(room.pinned_event_ids_stream());
    while room.pinned_event_ids().unwrap_or_default().is_empty() { if news.next().await.is_none() { return; } }
    match follow(&shared, &room, Place::Pinned).await {
        Ok(_open) => std::future::pending().await,
        Err(e) => tracing::warn!("pinned messages: {e:#}"),
    }
}

/// What a message said before each time it was changed.
async fn versions(room: &Room, id: &str) -> Result<Vec<(u64, String)>> {
    use matrix_sdk::{room::{IncludeRelations, RelationsOptions}, ruma::events::relation::RelationType};
    let id = EventId::parse(id)?;
    let first: serde_json::Value = room.load_or_fetch_event(&id, None).await?.raw().deserialize_as_unchecked()?;
    let wanted = RelationsOptions { include_relations: IncludeRelations::RelationsOfType(RelationType::Replacement), limit: Some(100u32.into()), ..Default::default() };
    let later: Vec<serde_json::Value> = room.relations(id, wanted).await?.chunk.into_iter().filter_map(|e| e.raw().deserialize_as_unchecked().ok()).collect();
    // Nobody else can change it, whatever they send.
    let mut all: Vec<_> = later.iter().filter(|e| e["sender"] == first["sender"]).chain([&first]).map(|e| (e["origin_server_ts"].as_u64().unwrap_or(0), event_text(e))).collect();
    all.sort_by_key(|v| v.0);
    Ok(all)
}

fn older(shared: Shared, timeline: Arc<SdkTimeline>, thread: bool) {
    let target = timeline.room().room_id().to_string();
    tokio::spawn(async move {
        let result = timeline.paginate_backwards(40).await;
        shared.update(|s| {
            let view = if thread { s.thread.as_mut().map(|t| &mut t.1) } else { Some(&mut s.timeline) };
            if let Some(view) = view.filter(|v| v.room == target) {
                view.loading = false;
                match result { Ok(start) => view.at_start = start, Err(e) => tracing::warn!("could not load history: {e}") }
            }
        });
    });
}

/// Whether someone came, left, was renamed or got another role.
fn people_changed(update: &matrix_sdk::sync::RoomUpdate) -> bool {
    use matrix_sdk::sync::{RoomUpdate, State as Changes};
    let RoomUpdate::Joined { updates, .. } = update else { return true };
    let about = |kind: Option<String>| kind.is_some_and(|k| k == "m.room.member" || k == "m.room.power_levels");
    let state = match &updates.state { Changes::Before(events) | Changes::After(events) => events };
    state.iter().any(|e| about(e.get_field("type").ok().flatten())) || updates.timeline.events.iter().any(|e| about(e.raw().get_field("type").ok().flatten()))
}

/// The first person linked to or named by address.
pub fn mentioned(text: &str) -> Option<String> { mentions(text).user_ids.first().map(ToString::to_string) }

async fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)] options.mode(0o600);
    let mut file = options.open(path).await?;
    file.write_all(bytes).await?;
    Ok(file.flush().await?)
}

/// Applies one change. Something that doesn't fit is left out, and the difference in length gives it away.
fn patch(rows: &mut Vec<Row>, change: VectorDiff<Row>) {
    match change {
        VectorDiff::Append { values } => rows.extend(values),
        VectorDiff::Clear => rows.clear(),
        VectorDiff::PushFront { value } => rows.insert(0, value),
        VectorDiff::PushBack { value } => rows.push(value),
        VectorDiff::PopFront => if !rows.is_empty() { rows.remove(0); },
        VectorDiff::PopBack => { rows.pop(); }
        VectorDiff::Insert { index, value } => if index <= rows.len() { rows.insert(index, value); },
        VectorDiff::Set { index, value } => if let Some(row) = rows.get_mut(index) { *row = value; },
        VectorDiff::Remove { index } => if index < rows.len() { rows.remove(index); },
        VectorDiff::Truncate { length } => rows.truncate(length),
        VectorDiff::Reset { values } => *rows = values.into_iter().collect(),
    }
}

enum Place { Room, At(OwnedEventId), Thread(OwnedEventId), Pinned }

/// After a gap in the sync, which there is whenever the server ends it, the SDK lets go of a conversation but for the newest
/// messages. What was shown before stays until as much is loaded again, or it would vanish and come back each time.
struct Mend { /** The oldest message that was there. */ first: String, known: HashSet<String>, since: Instant, /** Shows what there is by then. */ until: Instant }

impl Mend {
    /// No longer than this, and not much longer than it takes to have some of it.
    const MOST: Duration = Duration::from_secs(8);
    const SOME: Duration = Duration::from_secs(2);

    fn ids<'a>(items: impl IntoIterator<Item = &'a Arc<TimelineItem>>) -> impl Iterator<Item = String> { items.into_iter().filter_map(|i| i.as_event()?.event_id().map(ToString::to_string)) }

    /// `known` are the messages before the change, oldest first.
    fn needed(known: Vec<String>, now: impl Iterator<Item = String>) -> Option<Self> {
        let first = known.first()?.clone();
        let known: HashSet<String> = known.into_iter().collect();
        if now.filter(|id| known.contains(id)).count() * 2 >= known.len() { return None; }
        let since = Instant::now();
        Some(Self { first, known, since, until: since + Self::MOST })
    }

    fn done(&mut self, now: impl Iterator<Item = String>) -> bool {
        let mut some = false;
        for id in now { if id == self.first { return true; } some |= self.known.contains(&id); }
        if some { self.until = self.until.min(self.since + Self::SOME); }
        false
    }
}

/// Opens part of a room's history and mirrors it into the shared state.
async fn follow(shared: &Shared, room: &Room, place: Place) -> Result<Open> {
    fn view<'a>(s: &'a mut State, place: &Place) -> Option<&'a mut Vec<Row>> {
        match place { Place::Room | Place::At(_) => Some(&mut s.timeline.rows), Place::Thread(_) => s.thread.as_mut().map(|t| &mut t.1.rows), Place::Pinned => Some(&mut s.pinned) }
    }
    let focus = match &place {
        Place::Thread(id) => TimelineFocus::Thread { thread_id: id.clone() },
        Place::Room => TimelineFocus::Live { hide_threaded_events: true },
        Place::At(id) => TimelineFocus::Event { target: id.clone(), num_context_events: 30, thread_mode: TimelineEventFocusThreadMode::Automatic { hide_threaded_events: true } },
        Place::Pinned => TimelineFocus::PinnedEvents,
    };
    let hidden = shared.state.lock().unwrap().settings.view.hidden;
    let timeline = Arc::new(room.timeline_builder().with_focus(focus).event_filter(move |event, rules| hidden || matrix_sdk_ui::timeline::default_event_filter(event, rules)).build().await.context("couldn't load that part of the conversation")?);
    let me = room.own_user_id().to_owned();
    let (mut items, mut stream) = timeline.subscribe().await;
    let status = shared.clone();
    let loader = timeline.clone();
    match &place {
        Place::Room | Place::Thread(_) => older(shared.clone(), timeline.clone(), matches!(place, Place::Thread(_))),
        Place::At(_) => shared.update(|s| s.timeline.loading = false),
        Place::Pinned => {}
    }
    let task = Task(tokio::spawn(async move {
        let mut news: Option<Vec<VectorDiff<Arc<TimelineItem>>>> = None;
        let mut mend: Option<Mend> = None;
        // Whether the beginning is reached.
        let mut more: Option<std::pin::Pin<Box<dyn Future<Output = Option<bool>> + Send>>> = None;
        loop {
            let cut = matches!(place, Place::Room | Place::Thread(_)) && mend.is_none() && news.as_ref().is_some_and(|n| n.iter().any(|d| matches!(d, VectorDiff::Clear | VectorDiff::Reset { .. } | VectorDiff::Truncate { .. })) || n.iter().filter(|d| matches!(d, VectorDiff::Remove { .. } | VectorDiff::PopFront | VectorDiff::PopBack)).count() > 5);
            let known: Vec<String> = if cut { Mend::ids(&items).collect() } else { Vec::new() };
            // Only what changed is turned into rows again; a new message mustn't cost more in a long conversation.
            let changes = news.take().map(|diffs| diffs.into_iter().map(|d| { let fresh = d.clone().map(|i| convert::row(&i, &me)); d.apply(&mut items); fresh }).collect::<Vec<_>>());
            let mut whole = changes.is_none();
            if cut { mend = Mend::needed(known, Mend::ids(&items)); }
            if let Some(m) = &mut mend {
                if !m.done(Mend::ids(&items)) && Instant::now() < m.until {
                    let (reader, until) = (loader.clone(), m.until);
                    let load = more.get_or_insert_with(|| Box::pin(async move { reader.paginate_backwards(40).await.inspect_err(|e| tracing::warn!("could not load history: {e}")).ok() }));
                    tokio::select! {
                        batch = stream.next() => { news = batch; if news.is_none() { break; } }
                        start = load => {
                            // What it loaded may still be on its way. After a failure there is no use in going on.
                            more = if start == Some(false) { None } else { Some(Box::pin(std::future::pending())) };
                            if let Some(start) = start { status.update(|s| if let Some(at_start) = match &place { Place::Thread(_) => s.thread.as_mut().map(|t| &mut t.1.at_start), _ => Some(&mut s.timeline.at_start) } { *at_start = start; }); }
                            if start == Some(true) { m.until = m.until.min(Instant::now() + Duration::from_millis(300)); }
                            news = Some(Vec::new());
                        }
                        () = tokio::time::sleep_until(until.into()) => news = Some(Vec::new()),
                    }
                    continue;
                }
                (mend, more, whole) = (None, None, true);
            }
            let many = whole || changes.as_ref().is_some_and(|c| c.len() > 5);
            if !whole && let Some(changes) = changes { status.update(|s| if let Some(to) = view(s, &place) { for change in changes { patch(to, change); } whole = to.len() != items.len(); uploads::arrived(s); }); }
            if whole {
                let rows: Vec<Row> = items.iter().map(|i| convert::row(i, &me)).collect();
                // What was shown before stays until these are loaded.
                if !(rows.is_empty() && matches!(place, Place::Pinned)) { status.update(|s| if let Some(to) = view(s, &place) { *to = rows; uploads::arrived(s); }); }
            }
            // Older messages come in many parts, one right after the other. These are gathered, or each would be drawn on its own.
            if many { tokio::time::sleep(Duration::from_millis(100)).await; }
            news = stream.next().await;
            if news.is_none() { break; }
        }
    }));
    Ok(Open { timeline, _tasks: vec![task] })
}

async fn notify(shared: Shared, notification: Notification, room: Room) {
    use matrix_sdk::{deserialized_responses::RawAnySyncOrStrippedTimelineEvent as Event, ruma::push::Action};
    if !notification.actions.iter().any(Action::should_notify) { return; }
    let Event::Sync(event) = notification.event else { return };
    let Ok(Some(content)) = event.get_field::<serde_json::Value>("content") else { return };
    let Ok(Some(sender)) = event.get_field::<matrix_sdk::ruma::OwnedUserId>("sender") else { return };
    // The conversation in front of the user needs no notification.
    let (open, settings) = { let s = shared.state.lock().unwrap(); (s.focused && s.timeline.room == room.room_id().as_str(), s.settings.clone()) };
    if open || !settings.notifications { return; }
    let name = room.get_member_no_sync(&sender).await.ok().flatten().map_or_else(|| sender.to_string(), |m| m.name().to_owned());
    let title = room.cached_display_name().map(|n| n.to_string()).filter(|n| *n != name).map_or_else(|| name.clone(), |n| format!("{name} in {n}"));
    let body: String = content["body"].as_str().filter(|_| settings.notification_text).unwrap_or(crate::i18n::t("New message")).chars().take(200).collect();
    let loud = settings.sounds && notification.actions.iter().any(|a| a.sound().is_some());
    let (status, place) = (shared.clone(), room.room_id().to_string());
    let clicked = move || status.update(|s| s.ask = Some(Ask::Link(place.clone())));
    let shown = tokio::task::spawn_blocking(move || desktop::notify(&title, &body, loud, clicked)).await;
    if let Ok(Err(e)) = shown { tracing::info!("no notification service: {e:#}"); }
}

/// Shows a call's progress, and why it ended.
fn shown(shared: &Shared) -> engine::Publish {
    let status = shared.clone();
    Arc::new(move |call, error| status.update(|s| { s.call = call; if error.is_some() { s.error = error; } }))
}

/// Everything about calls between two people.
async fn direct(shared: &Shared, event: serde_json::Value, room: &Room) {
    let me = room.own_user_id().as_str();
    let (kind, sender) = (event["type"].as_str().unwrap_or_default(), event["sender"].as_str().unwrap_or_default());
    let id = event["content"]["call_id"].as_str().unwrap_or_default();
    // Over, or taken by another of our devices.
    let mine = sender == me;
    if matches!(kind, "m.call.hangup") || (mine && matches!(kind, "m.call.answer" | "m.call.reject")) {
        shared.offer.lock().unwrap().take_if(|o| o.call_id == id && (mine || o.sender == sender));
        let gone = shared.offer.lock().unwrap().is_none();
        shared.update(|s| { s.ringing.take_if(|r| r.direct && r.event_id == id && gone); });
    }
    let now = millis();
    let offer = if kind == "m.call.invite" && !mine { legacy::parse_offer(room.room_id().as_str(), me, &event, now).filter(|o| o.until > now) } else { None };
    shared.line.heard(room.room_id().as_str(), event);
    let Some(offer) = offer else { return };
    // Strangers in large rooms shouldn't be able to make everyone ring.
    let muted = room.cached_user_defined_notification_mode() == Some(matrix_sdk::notification_settings::RoomNotificationMode::Mute);
    if muted || room.joined_members_count() > 2 || shared.state.lock().unwrap().call.is_some() { return; }
    let member = match UserId::parse(&offer.sender) { Ok(user) => room.get_member_no_sync(&user).await.ok().flatten(), Err(_) => None };
    let caller = member.map_or_else(|| offer.sender.clone(), |m| m.name().to_owned());
    let (id, left) = (offer.call_id.clone(), offer.until - now);
    let ring = Ring { direct: true, room: offer.room.clone(), event_id: id.clone(), caller: caller.clone(), video: offer.video };
    *shared.offer.lock().unwrap() = Some(offer);
    shared.update(|s| s.ringing = Some(ring));
    let status = shared.clone();
    tokio::spawn(async move { tokio::time::sleep(Duration::from_millis(left)).await; status.offer.lock().unwrap().take_if(|o| o.call_id == id); status.update(|s| { s.ringing.take_if(|r| r.event_id == id); }); });
    tell_of_call(shared, room, crate::i18n::tf("{} is calling", &[&caller])).await;
}

/// Shows a call outside the window, as far as the user wants that.
async fn tell_of_call(shared: &Shared, room: &Room, title: String) {
    let (status, place, settings) = (shared.clone(), room.room_id().to_string(), shared.state.lock().unwrap().settings.clone());
    if !settings.notifications { return; }
    let clicked = move || status.update(|s| s.ask = Some(Ask::Link(place)));
    let _ = tokio::task::spawn_blocking(move || desktop::notify(&title, "", settings.sounds, clicked)).await;
}

/// Shows an incoming call, unless it is over, muted or our own.
async fn rung(shared: Shared, event: matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnySyncTimelineEvent>, room: Room) {
    let kind = event.get_field::<String>("type").ok().flatten().unwrap_or_default();
    if kind.starts_with("m.call.") && !kind.starts_with("m.call.member") { if let Ok(event) = event.deserialize_as_unchecked() { direct(&shared, event, &room).await; } return; }
    let ours = |sender: &str| sender == room.own_user_id().as_str();
    if kind == DECLINE_EVENT || kind == "m.rtc.decline" {
        // Declined on another of our devices.
        let Ok(event) = event.deserialize_as_unchecked::<serde_json::Value>() else { return };
        if event["sender"].as_str().is_some_and(ours) {
            shared.update(|s| { s.ringing.take_if(|r| event["content"]["m.relates_to"]["event_id"] == r.event_id.as_str()); });
        }
        return;
    }
    if kind != NOTIFY_EVENT && kind != "m.rtc.notification" { return; }
    let Ok(event) = event.deserialize_as_unchecked::<serde_json::Value>() else { return };
    let (Some(sender), Some(id), Some(sent)) = (event["sender"].as_str(), event["event_id"].as_str(), event["origin_server_ts"].as_u64()) else { return };
    let content = &event["content"];
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let left = signal::ring_until(content, sent).unwrap_or(0).saturating_sub(now);
    let muted = room.cached_user_defined_notification_mode() == Some(matrix_sdk::notification_settings::RoomNotificationMode::Mute);
    tracing::debug!("a call was announced as {}", content["notification_type"]);
    let inside = shared.state.lock().unwrap().call.as_ref().is_some_and(|c| c.room == room.room_id().as_str());
    if ours(sender) || left == 0 || muted || inside { tracing::debug!("no ring: ours {}, {left} ms left, muted {muted}, already inside {inside}", ours(sender)); return; }
    // Only someone who really is in the call can call. Their joining may arrive a little later.
    let mut waited = 0;
    while !in_call(&room).iter().any(|u| u == sender) {
        waited += 1;
        if waited > 20 { tracing::info!("a call was announced by someone who isn't in it"); return; }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let member = match UserId::parse(sender) { Ok(user) => room.get_member_no_sync(&user).await.ok().flatten(), Err(_) => None };
    let caller = member.map_or_else(|| sender.to_owned(), |m| m.name().to_owned());
    if content["notification_type"] == "ring" {
        let ring = Ring { direct: false, room: room.room_id().to_string(), event_id: id.into(), caller: caller.clone(), video: content["m.call.intent"] == "video" };
        shared.update(|s| s.ringing = Some(ring));
        let (status, id) = (shared.clone(), id.to_owned());
        tokio::spawn(async move { tokio::time::sleep(Duration::from_millis(left)).await; status.update(|s| { s.ringing.take_if(|r| r.event_id == id); }); });
    }
    let place = room.cached_display_name().map(|n| n.to_string()).filter(|n| *n != caller);
    let title = place.map_or_else(|| crate::i18n::tf("{} is calling", &[&caller]), |p| crate::i18n::tf("{} started a call in {}", &[&caller, &p]));
    tell_of_call(&shared, &room, title).await;
}

fn in_call(room: &Room) -> Vec<String> {
    let mut found: Vec<String> = room.active_room_call_participants().iter().map(ToString::to_string).collect();
    for member in engine::sticky_members(room) { if !found.contains(&member.user_id) { found.push(member.user_id); } }
    found
}

/// Notification bodies may contain markup, which senders must not control.
pub(crate) fn escape(text: &str) -> String { text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }

/// Adds one permission to the room's current levels. The levels come from the
/// server rather than the local copy, which may not have synced yet.
async fn allow_calls(room: &Room) -> Result<()> {
    use matrix_sdk::ruma::{api::client::state::get_state_event_for_key::v3::Request, events::StateEventType};
    let request = Request::new(room.room_id().to_owned(), StateEventType::RoomPowerLevels, String::new());
    let response = room.client().send(request).await?;
    let mut levels: serde_json::Value = serde_json::from_str(response.into_content().json().get())?;
    if levels["events"][MEMBER_EVENT] == 0 { return Ok(()); }
    if !levels["events"].is_object() { levels["events"] = serde_json::json!({}); }
    levels["events"][MEMBER_EVENT] = 0.into();
    room.send_state_event_raw("m.room.power_levels", "", levels).await.context("you can't change permissions here")?;
    Ok(())
}

/// Sync brings one event per room, often one that can't be a preview. Looks a
/// little further back in that case, but not through the whole history.
async fn find_preview(room: &Room) -> Result<()> {
    let client = room.client();
    let (cache, _guard) = client.event_cache().context("history isn't ready")?.room(room.room_id()).await?;
    for _ in 0..3 {
        // Lets the last batch be decrypted and considered first.
        tokio::time::sleep(Duration::from_millis(400)).await;
        if room.latest_event_timestamp().is_some() || cache.pagination().run_backwards_once(20).await?.reached_start { break; }
    }
    Ok(())
}

/// What has to be looked up in the store for a room. Kept until something about the room changes.
struct Looked { preview: String, other: Option<String>, inviter: Option<String> }
type Slow = std::collections::HashMap<OwnedRoomId, Looked>;

async fn look(room: &Room, membership: Membership) -> Looked {
    let inviter = if membership == Membership::Invited { room.invite_details().await.ok().and_then(|i| i.inviter) } else { None };
    Looked { preview: preview(&room.latest_event().await, room.own_user_id()), other: other(room, inviter.as_ref()).await, inviter: inviter.map(|m| m.user_id().to_string()) }
}

/// The picture of the other one in a conversation of two. The room itself rarely has one.
async fn other(room: &Room, inviter: Option<&matrix_sdk::room::RoomMember>) -> Option<String> {
    if room.avatar_url().is_some() || !room.is_dm() { return None; }
    if let Some(member) = inviter { return member.avatar_url().map(ToString::to_string); }
    let targets = room.direct_targets();
    let user = targets.iter().find_map(|t| t.as_user_id())?;
    if let Ok(Some(member)) = room.get_member_no_sync(user).await && let Some(url) = member.avatar_url() { return Some(url.to_string()); }
    // Not everybody is known here before the room was opened, but the server names the most important ones.
    room.heroes().await.into_iter().find(|h| h.user_id == user).and_then(|h| h.avatar_url).map(|u| u.to_string())
}

/// The one that a conversation of two is with.
fn partner(room: &Room) -> Option<String> {
    if !room.is_dm() || room.active_members_count() > 2 { return None; }
    let targets = room.direct_targets();
    let mut people = targets.iter().filter_map(|t| t.as_user_id()).filter(|u| *u != room.own_user_id());
    people.next().filter(|_| people.next().is_none()).map(ToString::to_string)
}

async fn room_rows(client: &Client, slow: &mut Slow) -> (Vec<RoomRow>, BTreeMap<String, Vec<String>>) {
    let (mut rows, mut children) = (Vec::new(), BTreeMap::new());
    for room in client.rooms() {
        let membership = match room.state() {
            RoomState::Joined => Membership::Joined,
            RoomState::Invited => Membership::Invited,
            RoomState::Knocked => Membership::Knocked,
            _ => continue,
        };
        if room.is_tombstoned() && room.successor_room().is_some_and(|n| client.get_room(&n.room_id).is_some()) { continue; }
        if room.is_space() { children.insert(room.room_id().to_string(), space_children(&room).await); }
        if !slow.contains_key(room.room_id()) { slow.insert(room.room_id().to_owned(), look(&room, membership).await); }
        let Some(looked) = slow.get(room.room_id()) else { continue };
        let recency: u64 = room.recency_stamp().map_or(0, Into::into);
        rows.push((recency, RoomRow {
            id: room.room_id().to_string(),
            name: match room.cached_display_name() { Some(n) => n.to_string(), None => room.display_name().await.map_or_else(|_| room.room_id().to_string(), |n| n.to_string()) },
            topic: room.topic().unwrap_or_default(),
            avatar: room.avatar_url().map(|u| u.to_string()),
            other: looked.other.clone(),
            preview: looked.preview.clone(),
            time_ms: room.latest_event_timestamp().map_or(0, |t| t.0.into()),
            unread: room.num_unread_messages(),
            mentions: room.num_unread_mentions(),
            marked_unread: room.is_marked_unread(),
            muted: room.cached_user_defined_notification_mode() == Some(matrix_sdk::notification_settings::RoomNotificationMode::Mute),
            notify: room.cached_user_defined_notification_mode().map(|m| match m {
                matrix_sdk::notification_settings::RoomNotificationMode::AllMessages => Notify::All,
                matrix_sdk::notification_settings::RoomNotificationMode::MentionsAndKeywordsOnly => Notify::Mentions,
                matrix_sdk::notification_settings::RoomNotificationMode::Mute => Notify::Nothing,
            }),
            pinned: room.pinned_event_ids().unwrap_or_default().iter().map(|id| id.to_string()).collect(),
            favourite: room.is_favourite(),
            low_priority: room.is_low_priority(),
            direct: room.is_dm(),
            encrypted: room.encryption_state().is_encrypted(),
            is_space: room.is_space(),
            inviter: looked.inviter.clone(),
            partner: partner(&room),
            video: room.room_type().is_some_and(|k| VIDEO_ROOMS.contains(&k.as_str())),
            public: room.is_public().unwrap_or(false),
            members: room.joined_members_count(),
            in_call: in_call(&room),
            membership,
        }));
    }
    // The server's order covers every room, even those without a preview yet.
    rows.sort_by(|(a, x), (b, y)| b.cmp(a).then(y.time_ms.cmp(&x.time_ms)).then_with(|| x.name.cmp(&y.name)));
    (rows.into_iter().map(|(_, row)| row).collect(), children)
}

fn preview(latest: &LatestEventValue, me: &UserId) -> String {
    let (content, sender, profile, mine) = match latest {
        LatestEventValue::None => return String::new(),
        LatestEventValue::RemoteInvite { .. } => return crate::i18n::t("Invitation").into(),
        LatestEventValue::Remote { content, sender, profile, is_own, .. } => (content, sender, profile, *is_own),
        LatestEventValue::Local { content, sender, profile, .. } => (content, sender, profile, true),
    };
    let name = match profile {
        TimelineDetails::Ready(p) => p.display_name.clone().unwrap_or_else(|| sender.to_string()),
        _ => sender.to_string(),
    };
    let text = convert::summary(content, &name, me);
    let text = text.lines().next().unwrap_or_default();
    // Status lines already name who did something.
    if !content.is_message() { text.to_owned() } else if mine { crate::i18n::tf("You: {}", &[text]) } else { format!("{name}: {text}") }
}

async fn space_children(space: &Room) -> Vec<String> {
    let events = space.get_state_events_static::<SpaceChildEventContent>().await.unwrap_or_default();
    // A child without any server to join through has been removed.
    let mut found: Vec<(Option<String>, OwnedRoomId)> = events.into_iter().filter_map(|raw| match raw.deserialize().ok()? {
        SyncOrStrippedState::Sync(e) => {
            let e = e.as_original()?.clone();
            (!e.content.via.is_empty()).then(|| (e.content.order.map(|o| o.to_string()), e.state_key))
        }
        SyncOrStrippedState::Stripped(_) => None,
    }).collect();
    found.sort_by(|a, b| (a.0.is_none(), a).cmp(&(b.0.is_none(), b)));
    found.into_iter().map(|(_, id)| id.to_string()).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_conversation_that_was_cut_waits_for_its_messages() {
        let ids = |range: std::ops::Range<u32>| range.map(|n| n.to_string());
        assert!(super::Mend::needed(ids(0..40).collect(), ids(1..41)).is_none(), "one that is gone is no gap");
        assert!(super::Mend::needed(Vec::new(), ids(0..3)).is_none());
        let mut mend = super::Mend::needed(ids(0..40).collect(), ids(40..41)).unwrap();
        let most = mend.until;
        assert!(!mend.done(ids(40..41)) && mend.until == most);
        // Some of it is there, so the rest gets less time.
        assert!(!mend.done(ids(10..41)) && mend.until < most);
        assert!(mend.done(ids(0..41)));
    }

    #[test]
    fn mentions_come_from_addresses_in_the_text() {
        let found = super::mentions("hi @ada:example.org, (@jonas:x) mail a@b.c and @nobody");
        assert_eq!(found.user_ids.iter().map(|u| u.as_str()).collect::<Vec<_>>(), ["@ada:example.org", "@jonas:x"]);
        assert!(!found.room);
        let picked = super::mentions("hi [Ada](https://matrix.to/#/@ada:example.org), ok");
        assert_eq!(picked.user_ids.iter().map(|u| u.as_str()).collect::<Vec<_>>(), ["@ada:example.org"]);
        assert!(super::mentions("@room: lunch").room);
    }
}
