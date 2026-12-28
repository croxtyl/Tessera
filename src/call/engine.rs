//! Runs one call: announces us, exchanges media keys and moves the media.
use super::{signal::{self, Format, Member, OutboundKey}, video::{self, Capture, Kind}};
use crate::{media::Chime, model::{Call, Caller, Frame, Hardware}, settings::Settings};
use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use livekit::{
    e2ee::{E2eeOptions, EncryptionType, key_provider::{KeyDerivationAlgorithm, KeyProvider, KeyProviderOptions}},
    options::{TrackPublishOptions, VideoCodec, VideoEncoding},
    prelude::*,
    webrtc::{prelude::*, video_frame::VideoFormatType, video_stream::native::NativeVideoStream},
};
use livekit::webrtc::video_source::RtcVideoSource;
use matrix_sdk::{
    Client, Room as MatrixRoom, deserialized_responses::RawAnySyncOrStrippedState,
    ruma::{UserId, api::client::delayed_events::update_delayed_event::UpdateAction, events::{AnySyncTimelineEvent, StateEventType}, serde::Raw},
};
use matrix_sdk_base::crypto::CollectStrategy;
use serde_json::{Value, json};
use std::{collections::{BTreeMap, HashMap, HashSet, VecDeque}, pin::pin, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use tokio::{sync::mpsc, task::JoinHandle, time::MissedTickBehavior};

/// Where our own audio comes from. Tests must not open a real microphone.
pub enum Input { Microphone, Synthetic(RtcAudioSource) }

#[allow(clippy::large_enum_variant)]
pub enum Control {
    Microphone(bool), Camera(bool), Screen { on: bool, /** One of [`video::screens`], or empty for any. */ source: String }, Hand(bool), Reaction(String), Devices(Settings), Leave,
    /// How large each picture is drawn, by person, device and whether it is a screen. What isn't in it is out of sight.
    Shown(Shown),
    /// Stops playing someone's sound here. Nobody else notices.
    Silence { user: String, device: String, on: bool },
    /// Stops receiving the screen someone shares. Nobody else notices.
    HideScreen { user: String, device: String, on: bool },
    /// Plays someone louder or quieter here, in percent.
    Loudness { user: String, device: String, percent: u32 },
    /// Nobody is heard here for now.
    Deafen(bool),
    /// Only between two people: makes the other one wait.
    Hold(bool),
}

pub type Shown = BTreeMap<(String, String, bool), u32>;

pub type Publish = Arc<dyn Fn(Option<Call>, Option<String>) + Send + Sync>;

pub fn start(client: Client, room: MatrixRoom, video: bool, input: Input, settings: Settings, publish: Publish) -> mpsc::UnboundedSender<Control> {
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let error = super::finish(run(client, room, video, input, settings, rx, publish.clone())).await;
        publish(None, error);
    });
    tx
}

/// Everything sound can come from or go to.
pub fn hardware() -> Hardware {
    let Ok(audio) = PlatformAudio::new() else { return Hardware { cameras: video::cameras(), screens: video::screens(), ..Hardware::default() } };
    Hardware {
        microphones: audio.recording_devices().map(|d| (d.id.to_string(), d.name)).collect(),
        speakers: audio.playout_devices().map(|d| (d.id.to_string(), d.name)).collect(),
        cameras: video::cameras(),
        screens: video::screens(),
    }
}

/// How the camera or a screen is to be sent.
fn publishing(screen: bool, settings: &Settings) -> TrackPublishOptions {
    let quality = if screen { &settings.calls.screen } else { &settings.calls.camera };
    let video_codec = match quality.codec.as_str() { "vp9" => VideoCodec::VP9, "h264" => VideoCodec::H264, "av1" => VideoCodec::AV1, _ => VideoCodec::VP8 };
    let chosen = quality.kbps > 0 || quality.fps > 0;
    let video_encoding = chosen.then(|| VideoEncoding { max_bitrate: u64::from(if quality.kbps > 0 { quality.kbps } else if screen { 3_000 } else { 1_700 }) * 1000, max_framerate: f64::from(if quality.fps > 0 { quality.fps } else { 30 }) });
    TrackPublishOptions { source: if screen { TrackSource::Screenshare } else { TrackSource::Camera }, simulcast: !screen, video_codec, video_encoding, ..Default::default() }
}

/// Uses the chosen devices; ones that are gone leave the current ones.
pub(super) fn switch(audio: &PlatformAudio, settings: &Settings) {
    // Counts for tracks that are made from now on.
    webrtc_sys::audio_track::ffi::set_voice_options(settings.calls.echo_cancellation, settings.calls.noise_suppression, settings.calls.auto_gain);
    if let Some(d) = audio.recording_devices().find(|d| d.id.as_str() == settings.microphone)
        && let Err(e) = audio.switch_recording_device(&d.id) { tracing::warn!("couldn't use {}: {e}", d.name); }
    if let Some(d) = audio.playout_devices().find(|d| d.id.as_str() == settings.speaker)
        && let Err(e) = audio.switch_playout_device(&d.id) { tracing::warn!("couldn't use {}: {e}", d.name); }
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }

#[derive(Default)]
pub(super) struct Media {
    pub(super) video: Option<Arc<Frame>>, pub(super) screen: Option<Arc<Frame>>, locked: bool, pub(super) heard: bool, pub(super) speaking: bool,
    /// What they send without encryption in an encrypted call. It is never played.
    open: HashSet<TrackSid>,
}

/// Media by SFU identity, written by the frame readers.
pub(super) type Shared = Arc<Mutex<HashMap<String, Media>>>;

/// How wide pictures are drawn, by SFU identity and whether it is a screen. `None` until the window says so.
pub(super) type Sizes = Arc<Mutex<Option<HashMap<(String, bool), u32>>>>;

/// Notices whether anything can be heard, for calls where no server tells.
pub(super) async fn read_sound(track: livekit::webrtc::audio_track::RtcAudioTrack, who: String, media: Shared, changed: mpsc::UnboundedSender<()>) {
    let mut frames = livekit::webrtc::audio_stream::native::NativeAudioStream::new(track, 16_000, 1);
    let (mut sum, mut count, mut last) = (0.0f64, 0usize, false);
    while let Some(frame) = futures_util::StreamExt::next(&mut frames).await {
        sum += frame.data.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
        count += frame.data.len();
        if count < 4_800 { continue; }
        let speaking = (sum / count as f64).sqrt() > 400.0;
        (sum, count) = (0.0, 0);
        if speaking != last {
            last = speaking;
            let mut media = media.lock().unwrap();
            let entry = media.entry(who.clone()).or_default();
            (entry.speaking, entry.heard) = (speaking, entry.heard || speaking);
            drop(media);
            if changed.send(()).is_err() { return; }
        }
    }
}

struct Link { room: Room, _events: Running }

/// What is needed to reach others: their devices with keys, and their media servers.
#[derive(Clone)]
struct Reach {
    /** Our name in this call. */ member_id: String, client: Client, room: MatrixRoom, me: String, device: String, keys: Option<KeyProvider>,
    media: Shared, sizes: Sizes, changed: mpsc::UnboundedSender<()>, http: reqwest::Client, only_verified: bool,
}

struct Engine {
    reach: Reach, asked: HashSet<String>,
    /// By membership: the event that raised the hand, empty while it is being sent.
    hands: HashMap<String, String>,
    /// Hands that went down again. News of them can be older than that.
    lowered: HashSet<String>,
    /// By membership: what was shown, and until when.
    reactions: HashMap<String, (String, u64)>,
    links: BTreeMap<String, Link>, opening: HashSet<String>,
    /// Media servers that couldn't be reached: how often, and when to try again.
    failed: HashMap<String, (u32, Instant)>,
    shown: Option<Shown>, silenced: HashSet<(String, String)>, deaf: bool,
    /// In percent, by person; and what each track was set to.
    loudness: HashMap<(String, String), u32>, set: HashMap<String, u32>,
    /// When a hand was first seen, by membership.
    raised: HashMap<String, u64>,
    /// Who was there and who had reacted when we last looked.
    there: Option<HashSet<(String, String)>>, reacted: HashSet<String>,
    /// What the media servers were told about each picture.
    told: HashMap<TrackSid, u32>,
    /// Shared screens the user doesn't want to see. What the same person shares later is another one.
    hidden: HashSet<TrackSid>,
}

/// More media servers than this in one call aren't there for the call.
const MOST_LINKS: usize = 32;

/// Results of what runs beside the call. Muting and leaving must never wait for the network, nor for a server that
/// someone else in the call picked.
enum News {
    Linked(String, Result<Link>),
    /// The new key has been out for long enough to be used.
    Switch,
    Shared(Vec<Member>),
    /// We are in the call under a new event; `older` is the one for apps that don't know the newer kind.
    Joined { id: String, older: bool },
    /// A raised hand was also attached to the older announcement: the hand, and its copy.
    Echoed(String, String),
    Raised { membership: String, sent: Result<String, String> },
    Sending(bool, Result<(Capture, TrackSid, Running)>),
    /// The camera or the screen ended by itself, and why.
    Over(bool, TrackSid, String),
    Problem(String),
    /// The microphone was sent anew.
    Voice,
}

/// Stops its task when dropped; frame streams would otherwise never end.
pub(super) struct Running(pub(super) JoinHandle<()>);
impl Drop for Running { fn drop(&mut self) { self.0.abort(); } }

/// Tells the room that we are in the call, and that we left.
#[derive(Clone)]
struct Presence { client: Client, room: MatrixRoom, me: String, device: String, member_id: String, own: (String, Option<String>), state_key: String, sticky: bool, /** Goes along with a sticky one. */ older: bool, video: bool, joined: u64, /** Our leave, which the server publishes unless we keep telling it not to. */ leave: Arc<Mutex<Option<String>>> }

impl Presence {
    async fn announce(&self, expires: u64) -> matrix_sdk::Result<String> {
        if self.sticky {
            let content = signal::sticky_membership(&self.me, &self.device, &self.member_id, &self.state_key, &self.own, self.room.room_id().as_str(), self.video);
            return Ok(self.room.send_raw(signal::STICKY_EVENT, content).with_sticky_duration(Duration::from_millis(signal::STICKY_MS)).await?.response.event_id.to_string());
        }
        let content = signal::membership(&self.device, &self.member_id, &self.own, self.room.room_id().as_str(), expires, Some(self.joined), self.video);
        Ok(self.room.send_state_event_raw(signal::MEMBER_EVENT, &self.state_key, content).await?.event_id.to_string())
    }

    async fn schedule(&self) {
        let delay = Duration::from_millis(signal::LEAVE_DELAY_MS);
        let scheduled = if self.sticky { self.room.send_raw(signal::STICKY_EVENT, signal::sticky_leave(&self.member_id, &self.state_key)).with_sticky_duration(Duration::from_millis(signal::STICKY_MS)).into_delayed(delay).await.map(|r| r.delay_id) }
            else { self.room.send_state_event_raw(signal::MEMBER_EVENT, &self.state_key, json!({})).into_delayed(delay).await.map(|r| r.delay_id) };
        *self.leave.lock().unwrap() = scheduled.inspect_err(|e| tracing::warn!("server can't schedule our leave: {e}")).ok();
    }

    /// Keeps us in the call for as long as it runs.
    async fn keep(self, tell: mpsc::UnboundedSender<News>) {
        let (mut expires, mut renew) = (signal::EXPIRY_MS, self.joined + signal::STICKY_MS / 2);
        let mut refresh = tokio::time::interval(Duration::from_millis(signal::LEAVE_REFRESH_MS));
        refresh.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            refresh.tick().await;
            let scheduled = self.leave.lock().unwrap().clone();
            let alive = match scheduled {
                Some(id) => match self.client.update_delayed_event(id, UpdateAction::Restart, None).await {
                    Ok(_) => true,
                    Err(e) => { tracing::info!("leave event has to be scheduled again: {e}"); false }
                },
                None => false,
            };
            if !alive { self.schedule().await; }
            // The server may have published our leave while we were offline.
            let listed = self.listed().await;
            let ending = if self.sticky { renew < now() } else { self.joined + expires < now() + signal::EXPIRY_MS / 4 };
            if ending { expires += signal::EXPIRY_MS; renew = now() + signal::STICKY_MS / 2; }
            if ending || (!alive && !listed) {
                match self.announce(expires).await {
                    Ok(id) => { let _ = tell.send(News::Joined { id, older: self.older }); }
                    Err(e) => tracing::warn!("couldn't renew membership: {e}"),
                }
            }
        }
    }

    /// Whether others can still see this announcement.
    async fn listed(&self) -> bool {
        if self.sticky { return sticky_members(&self.room).iter().any(|m| m.user_id == self.me && m.device_id == self.device); }
        let Ok(Some(RawAnySyncOrStrippedState::Sync(raw))) = self.room.get_state_event(StateEventType::CallMember, &self.state_key).await else { return false };
        serde_json::from_str::<Value>(raw.json().get()).is_ok_and(|e| signal::parse_member(&self.me, &e["content"], e["origin_server_ts"].as_u64().unwrap_or(0), now()).is_some())
    }

    async fn depart(&self) -> Result<()> {
        const PATIENCE: Duration = Duration::from_secs(5);
        let scheduled = self.leave.lock().unwrap().take();
        if let Some(id) = scheduled && matches!(tokio::time::timeout(PATIENCE, self.client.update_delayed_event(id, UpdateAction::Send, None)).await, Ok(Ok(_))) { return Ok(()); }
        let direct = async {
            if self.sticky { self.room.send_raw(signal::STICKY_EVENT, signal::sticky_leave(&self.member_id, &self.state_key)).with_sticky_duration(Duration::from_millis(signal::STICKY_MS)).await.map(drop) }
            else { self.room.send_state_event_raw(signal::MEMBER_EVENT, &self.state_key, json!({})).await.map(drop) }
        };
        Ok(tokio::time::timeout(PATIENCE, direct).await.context("the server didn't answer")??)
    }
}

/// A call that is up and running.
struct Started { engine: Engine, presence: Presence, membership: String, /** The announcement for older apps. */ older: Option<(Presence, String)>, local: LocalParticipant, track: LocalAudioTrack, audio: Option<PlatformAudio>, outbound: OutboundKey, view: Call }

#[allow(clippy::too_many_arguments)]
async fn begin(client: &Client, room: &MatrixRoom, video: bool, input: Input, settings: &Settings, mut view: Call, changed: mpsc::UnboundedSender<()>, quiet: &AtomicBool) -> Result<Started> {
    let me = client.user_id().context("not signed in")?.to_string();
    let device = client.device_id().context("not signed in")?.to_string();
    let sticky = settings.new_calls && client.supports_sticky_events().await.unwrap_or(false);
    let member_id = if sticky { format!("{:032x}", rand::random::<u128>()) } else { format!("{me}:{device}") };

    let ours = service_url(client).await?;
    let own = match ours { Some(found) => found, None => members(room).await?.into_iter().find_map(|m| Some((m.service_url?, m.server_name))).context("this homeserver has no call service")? };
    let own_service = own.0.clone();
    let keys = view.encrypted.then(|| KeyProvider::new(KeyProviderOptions {
        ratchet_window_size: 10, key_ring_size: 256, key_derivation_algorithm: KeyDerivationAlgorithm::HKDF, ..KeyProviderOptions::default()
    }));
    let reach = Reach { member_id: member_id.clone(), client: client.clone(), room: room.clone(), me: me.clone(), device: device.clone(), keys, media: Shared::default(), sizes: Sizes::default(), changed, http: web(), only_verified: settings.only_verified };
    let link = reach.connect(&own_service, own.1.as_deref(), true).await?;
    let local = link.room.local_participant();
    let engine = Engine { reach, asked: HashSet::new(), hands: HashMap::new(), lowered: HashSet::new(), reactions: HashMap::new(), links: BTreeMap::from([(own_service.clone(), link)]), opening: HashSet::new(), failed: HashMap::new(), shown: None, silenced: HashSet::new(), deaf: false, loudness: HashMap::new(), set: HashMap::new(), raised: HashMap::new(), there: None, reacted: HashSet::new(), told: HashMap::new(), hidden: HashSet::new() };
    let outbound = OutboundKey::new(now());
    engine.use_key(&own_service, (outbound.index, outbound.key));

    // Dropping `audio` turns the microphone and speakers off again.
    let (source, audio) = match input {
        Input::Microphone => { let audio = PlatformAudio::new().context("no audio device")?; switch(&audio, settings); (audio.rtc_source(), Some(audio)) }
        Input::Synthetic(source) => (source, None),
    };
    if audio.is_some() {
        // Asking a camera what it can do takes a moment.
        let found = tokio::task::spawn_blocking(hardware).await.unwrap_or_default();
        (view.microphones, view.speakers, view.cameras, view.screens) = (found.microphones, found.speakers, found.cameras, found.screens);
    }
    let track = LocalAudioTrack::create_audio_track("microphone", source);
    if quiet.load(Ordering::Relaxed) { track.mute(); }
    local.publish_track(LocalTrack::Audio(track.clone()), TrackPublishOptions { source: TrackSource::Microphone, ..Default::default() }).await?;
    engine.use_key(&own_service, (outbound.index, outbound.key));

    let version = room.version().map(|v| v.to_string()).unwrap_or_default();
    // A name of its own, so that what is left of a call of the newer kind doesn't hide one of the older kind.
    let state_key = signal::state_key(&me, &device, &version) + if sticky { "_sticky" } else { "" };
    let presence = Presence { state_key, client: client.clone(), room: room.clone(), me, device, member_id, own, sticky, older: false, video, joined: now(), leave: Arc::default() };
    presence.schedule().await;
    let first = members(room).await?.is_empty();
    let membership = presence.announce(signal::EXPIRY_MS).await.context("couldn't join the call")?;
    // Element up to 1.12.25 reads an early draft of the sticky message, and other apps none at all, but they all
    // read room state. Not everyone may write that, so the call goes on without it. A media server named directly
    // is of no use to those apps.
    let mut older = None;
    if sticky && !signal::is_media_server(&own_service) {
        let second = Presence { sticky: false, older: true, leave: Arc::default(), ..presence.clone() };
        match second.announce(signal::EXPIRY_MS).await {
            Ok(id) => { second.schedule().await; older = Some((second, id)); }
            Err(e) => tracing::info!("older apps won't see us in the call: {e}"),
        }
    }
    // Whoever starts a call tells the room; only direct chats actually ring.
    if first {
        let ring = room.is_direct().await.unwrap_or(false);
        if let Err(e) = room.send_raw(signal::NOTIFY_EVENT, signal::ring(&membership, ring, video, now())).await { tracing::warn!("couldn't announce the call: {e}"); }
    }
    view.connected = true;
    Ok(Started { engine, presence, membership, older, local, track, audio, outbound, view })
}

async fn run(client: Client, room: MatrixRoom, video: bool, input: Input, mut settings: Settings, mut control: mpsc::UnboundedReceiver<Control>, publish: Publish) -> Result<()> {
    let encrypted = room.latest_encryption_state().await?.is_encrypted();
    let mut view = Call { room: room.room_id().to_string(), encrypted, mic: true, ..Call::default() };
    publish(Some(view.clone()), None);

    // Hands and reactions are messages which point at someone's membership.
    let (said, mut sayings) = mpsc::unbounded_channel::<Value>();
    let handler = client.add_room_event_handler(room.room_id(), { let said = said.clone(); move |event: Raw<AnySyncTimelineEvent>, room: MatrixRoom| {
        let said = said.clone();
        opened(room, event, async move |event| if let Ok(event) = event.deserialize_as_unchecked::<Value>() { let _ = said.send(event); })
    } });
    let _listening = client.event_handler_drop_guard(handler);

    // Listen for keys before announcing ourselves, so none can be missed.
    let mut incoming = pin!(client.subscribe_to_custom_to_device_messages(vec![signal::KEYS_LEGACY.into(), signal::KEYS_STABLE.into()]));
    let mut updates = room.subscribe_to_updates();
    let synthetic = matches!(input, Input::Synthetic(_));
    let (changed, mut changes) = mpsc::unbounded_channel();

    // Someone may think better of it while this is still connecting.
    let (mut early, quiet) = (Vec::new(), AtomicBool::new(false));
    let started = {
        let mut beginning = pin!(begin(&client, &room, video, input, &settings, view.clone(), changed, &quiet));
        loop { tokio::select! {
            started = &mut beginning => break started?,
            command = control.recv() => match command {
                None | Some(Control::Leave) => return Ok(()),
                Some(Control::Microphone(on)) => { quiet.store(!on, Ordering::Relaxed); view.mic = on; publish(Some(view.clone()), None); early.push(Control::Microphone(on)); }
                Some(other) => early.push(other),
            },
        } }
    };
    let Started { mut engine, presence, mut membership, older, local, mut track, audio, mut outbound, view: ready } = started;
    view = Call { mic: view.mic, ..ready };
    let (me, device, own_service) = (presence.me.clone(), presence.device.clone(), presence.own.0.clone());
    let (tell, mut news) = mpsc::unbounded_channel::<News>();
    let keeper = Running(tokio::spawn(presence.clone().keep(tell.clone())));
    let (older, mut older_membership) = older.unzip();
    let older_keeper = older.clone().map(|o| Running(tokio::spawn(o.keep(tell.clone()))));
    // The copy of our raised hand for older apps: the hand it belongs to, and itself.
    let mut echo: Option<(String, String)> = None;
    let mut early = VecDeque::from(early);

    let mut refresh = tokio::time::interval(Duration::from_millis(signal::LEAVE_REFRESH_MS));
    refresh.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut redraw = tokio::time::interval(Duration::from_millis(33));
    redraw.set_missed_tick_behavior(MissedTickBehavior::Skip);
    // Starting a capture can take as long as the user needs to pick a screen,
    // so it happens elsewhere and the result comes back here.
    let (captured, mut captures) = mpsc::unbounded_channel::<(bool, Result<Capture>)>();
    let mut sending: HashMap<bool, (Capture, TrackSid, Running)> = HashMap::new();
    let mut wanted = HashMap::from([(false, false), (true, false)]);
    let (mut people, mut dirty, mut resync) = (Vec::new(), true, true);
    // The key in use, which stays behind a new one until others have that; and whether one is on its way.
    let (mut key, mut sharing) = ((outbound.index, outbound.key), false);
    let withdraw = |sid: TrackSid| { let local = local.clone(); tokio::spawn(async move { if let Err(e) = local.unpublish_track(&sid).await { tracing::warn!("couldn't withdraw the video: {e}"); } }); };
    let raise = |membership: String| { let (room, tell) = (room.clone(), tell.clone()); tokio::spawn(async move {
        let sent = room.send_raw("m.reaction", hand(&membership)).await.map(|s| s.response.event_id.to_string()).map_err(|e| e.to_string());
        let _ = tell.send(News::Raised { membership, sent });
    }); };
    let repeat = |raised: String, older: Option<String>| if let Some(older) = older { let (room, tell) = (room.clone(), tell.clone()); tokio::spawn(async move {
        match room.send_raw("m.reaction", hand(&older)).await { Ok(s) => { let _ = tell.send(News::Echoed(raised, s.response.event_id.to_string())); } Err(e) => tracing::info!("older apps won't see the hand: {e}") }
    }); };
    let lower = |raised: String| { let (room, tell) = (room.clone(), tell.clone()); tokio::spawn(async move {
        if let Ok(id) = matrix_sdk::ruma::EventId::parse(raised) && let Err(e) = room.redact(&id, None, None).await { let _ = tell.send(News::Problem(format!("Couldn't lower your hand: {e}"))); }
    }); };

    let outcome = loop {
        if resync {
            resync = false;
            dirty = true;
            // Keep the call going if the list can't be read this time.
            match members(&room).await { Ok(found) => people = found, Err(e) => tracing::warn!("couldn't read who is in the call: {e:#}") }
            let others: Vec<Member> = people.iter().filter(|m| (&m.user_id, &m.device_id) != (&me, &device)).cloned().collect();
            if encrypted && !sharing {
                let update = outbound.update(&others, now());
                let fresh = (outbound.index, outbound.key);
                if update.send_to.is_empty() { if update.rotated { key = fresh; engine.use_key(&own_service, key); } }
                else {
                    sharing = true;
                    let (reach, tell) = (engine.reach.clone(), tell.clone());
                    tokio::spawn(async move {
                        let mut work = pin!(reach.send_key(fresh, &update.send_to));
                        // A departed member must not follow for long, even if someone else can't be reached.
                        let early = if update.rotated { tokio::time::timeout(Duration::from_secs(5), &mut work).await.ok() } else { None };
                        if update.rotated { let _ = tell.send(News::Switch); }
                        let _ = tell.send(News::Shared(match early { Some(reached) => reached, None => work.await }));
                    });
                }
            }
            engine.catch_up(&people, &said);
            engine.link_up(&others, &own_service, &tell);
        }
        tokio::select! {
            command = async { match early.pop_front() { Some(command) => Some(command), None => control.recv().await } } => match command {
                Some(Control::Microphone(on)) => { if on { track.unmute() } else { track.mute() } view.mic = on; dirty = true; }
                Some(control @ (Control::Camera(on) | Control::Screen { on, .. })) => {
                    let (screen, path) = match control { Control::Screen { source, .. } => (true, source), _ => (false, settings.camera.clone()) };
                    if wanted.insert(screen, on) == Some(on) { continue; }
                    if on {
                        let kind = if synthetic { Kind::Pattern } else if screen { Kind::Screen } else { Kind::Camera };
                        let (tx, wishes) = (captured.clone(), settings.calls.clone());
                        tokio::task::spawn_blocking(move || { let _ = tx.send((screen, video::start(kind, &path, &wishes))); });
                    } else if let Some((_capture, sid, preview)) = sending.remove(&screen) {
                        drop(preview);
                        if let Some(m) = engine.reach.media.lock().unwrap().get_mut(local.identity().as_str()) { if screen { m.screen = None } else { m.video = None } }
                        withdraw(sid);
                    }
                    (view.camera, view.sharing) = (wanted[&false], wanted[&true]);
                    dirty = true;
                }
                Some(Control::Hand(true)) => {
                    if engine.hands.contains_key(&membership) { continue; }
                    engine.hands.insert(membership.clone(), String::new());
                    dirty = true;
                    raise(membership.clone());
                }
                Some(Control::Hand(false)) => if let Some(raised) = engine.hands.remove(&membership) {
                    dirty = true;
                    // One that is still on its way is taken back once it has arrived.
                    if let Some((_, copy)) = echo.take_if(|e| e.0 == raised) { lower(copy); }
                    if !raised.is_empty() { engine.lowered.insert(raised.clone()); lower(raised); }
                },
                Some(Control::Reaction(emoji)) => {
                    engine.reactions.insert(membership.clone(), (emoji.clone(), now() + SHOWN_MS));
                    dirty = true;
                    let (room, tell, content, older) = (room.clone(), tell.clone(), signal::reaction(&membership, &emoji), older_membership.as_ref().map(|id| signal::reaction(id, &emoji)));
                    tokio::spawn(async move {
                        if let Err(e) = room.send_raw(signal::REACTION_EVENT, content).await { let _ = tell.send(News::Problem(format!("Couldn't react: {e}"))); return; }
                        if let Some(content) = older && let Err(e) = room.send_raw(signal::REACTION_EVENT, content).await { tracing::info!("older apps won't see the reaction: {e}"); }
                    });
                }
                Some(Control::Devices(new)) => {
                    let voice = |s: &Settings| (s.calls.echo_cancellation, s.calls.noise_suppression, s.calls.auto_gain);
                    let microphone = voice(&new) != voice(&settings);
                    let camera = new.camera != settings.camera || new.calls.background != settings.calls.background || new.calls.camera != settings.calls.camera;
                    settings = new;
                    if let Some(audio) = &audio {
                        switch(audio, &settings);
                        // What happens to the sound is decided when a track is made, so there has to be a new one.
                        if microphone {
                            let fresh = LocalAudioTrack::create_audio_track("microphone", audio.rtc_source());
                            if !view.mic { fresh.mute(); }
                            let old = std::mem::replace(&mut track, fresh.clone());
                            old.mute();
                            let (local, tell) = (local.clone(), tell.clone());
                            tokio::spawn(async move {
                                if let Err(e) = local.unpublish_track(&old.sid()).await { tracing::warn!("couldn't withdraw the microphone: {e}"); }
                                let _ = tell.send(match local.publish_track(LocalTrack::Audio(fresh), TrackPublishOptions { source: TrackSource::Microphone, ..Default::default() }).await { Ok(_) => News::Voice, Err(e) => News::Problem(format!("The others can't hear you any more: {e}")) });
                            });
                        }
                    }
                    // Starts over with the other camera.
                    if camera && let Some((_capture, sid, _preview)) = sending.remove(&false) {
                        withdraw(sid);
                        let (tx, path, wishes) = (captured.clone(), settings.camera.clone(), settings.calls.clone());
                        tokio::task::spawn_blocking(move || { let _ = tx.send((false, video::start(if synthetic { Kind::Pattern } else { Kind::Camera }, &path, &wishes))); });
                    }
                }
                Some(Control::Shown(shown)) => { engine.shown = Some(shown); dirty = true; }
                Some(Control::Silence { user, device, on }) => { if on { engine.silenced.insert((user, device)); } else { engine.silenced.remove(&(user, device)); } dirty = true; }
                Some(Control::HideScreen { user, device, on }) => { engine.hide(&people, &user, &device, on); dirty = true; }
                Some(Control::Loudness { user, device, percent }) => { engine.loudness.insert((user, device), percent.min(200)); dirty = true; }
                Some(Control::Deafen(on)) => { (engine.deaf, view.deaf) = (on, on); dirty = true; }
                Some(Control::Hold(_)) => {}
                Some(Control::Leave) | None => break Ok(()),
            },
            Some(event) = sayings.recv() => { engine.hear(&event, &people); dirty = true; }
            Some(message) = incoming.next() => {
                // Keys sent without encryption are never trusted.
                let (Some(keys), Some(info)) = (&engine.reach.keys, &message.encryption_info) else { continue };
                let content = message.raw.get_field::<Value>("content").ok().flatten().unwrap_or_default();
                let Some(key) = signal::parse_key_message(room.room_id().as_str(), info.sender.as_str(), info.sender_device.as_ref().map(|d| d.as_str()), &content) else { continue };
                if (&key.user_id, &key.device_id) == (&me, &device) { continue; }
                for identity in signal::identities(&key.user_id, &key.device_id, &key.member_id) {
                    keys.set_key(&identity.into(), key.index.into(), key.key.clone());
                }
            }
            update = updates.recv() => if !matches!(update, Err(tokio::sync::broadcast::error::RecvError::Closed)) { resync = true; } else { break Err(anyhow::anyhow!("sync stopped")) },
            _ = refresh.tick() => resync = true,
            Some(arrived) = news.recv() => match arrived {
                News::Linked(url, made) => {
                    engine.opening.remove(&url);
                    match made {
                        Ok(link) => { engine.failed.remove(&url); engine.links.insert(url, link); }
                        Err(e) => {
                            let times = engine.failed.get(&url).map_or(0, |f| f.0);
                            tracing::warn!("couldn't reach {url}: {e:#}");
                            engine.failed.insert(url, (times + 1, Instant::now() + Duration::from_secs(5 << times.min(6))));
                        }
                    }
                    resync = true;
                }
                News::Switch => { key = (outbound.index, outbound.key); engine.use_key(&own_service, key); }
                // Someone we couldn't reach is retried on the next refresh.
                News::Shared(reached) => { sharing = false; outbound.mark_shared(&reached); resync |= !reached.is_empty(); }
                News::Joined { id, older: true } => {
                    if let Some(raised) = engine.hands.get(&membership).filter(|r| !r.is_empty()) { repeat(raised.clone(), Some(id.clone())); }
                    older_membership = Some(id);
                }
                // Lowered in the meantime, or raised anew.
                News::Echoed(raised, copy) => if engine.hands.get(&membership) == Some(&raised) { echo = Some((raised, copy)); } else { lower(copy); },
                News::Joined { id, older: false } => {
                    // A raised hand belongs to the old membership.
                    if engine.hands.remove(&membership).is_some() { engine.hands.insert(id.clone(), String::new()); raise(id.clone()); }
                    membership = id;
                    resync = true;
                }
                News::Raised { membership: about, sent } => {
                    dirty = true;
                    match (sent, engine.hands.get_mut(&about)) {
                        (Ok(id), Some(raised)) => { raised.clone_from(&id); repeat(id, older_membership.clone()); }
                        // Lowered again in the meantime.
                        (Ok(id), None) => { engine.lowered.insert(id.clone()); lower(id); }
                        (Err(e), _) => { engine.hands.remove(&about); publish(Some(view.clone()), Some(format!("Couldn't raise your hand: {e}"))); }
                    }
                }
                News::Sending(screen, started) => {
                    match started {
                        Ok((mut capture, sid, preview)) => if wanted[&screen] && !sending.contains_key(&screen) { let (tell, about) = (tell.clone(), sid.clone()); capture.when_over(move |why| { let _ = tell.send(News::Over(screen, about, why)); }); sending.insert(screen, (capture, sid, preview)); engine.use_key(&own_service, key); } else { drop((capture, preview)); withdraw(sid); },
                        Err(e) => { wanted.insert(screen, false); publish(Some(view.clone()), Some(format!("{e:#}"))); }
                    }
                    (view.camera, view.sharing) = (wanted[&false], wanted[&true]);
                    dirty = true;
                }
                News::Over(screen, sid, why) => if sending.get(&screen).is_some_and(|s| s.1 == sid) {
                    sending.remove(&screen);
                    if let Some(m) = engine.reach.media.lock().unwrap().get_mut(local.identity().as_str()) { if screen { m.screen = None } else { m.video = None } }
                    withdraw(sid);
                    wanted.insert(screen, false);
                    (view.camera, view.sharing) = (wanted[&false], wanted[&true]);
                    dirty = true;
                    publish(Some(view.clone()), Some(why));
                },
                News::Voice => engine.use_key(&own_service, key),
                News::Problem(text) => publish(Some(view.clone()), Some(text)),
            },
            Some((screen, result)) = captures.recv() => {
                // Switched off again in the meantime, or already running.
                if !wanted[&screen] || sending.contains_key(&screen) { continue; }
                let options = publishing(screen, &settings);
                let (local, media, sizes, changed, tell) = (local.clone(), engine.reach.media.clone(), engine.reach.sizes.clone(), engine.reach.changed.clone(), tell.clone());
                tokio::spawn(async move {
                    let started = async {
                        let capture = result?;
                        let name = if screen { "screen" } else { "camera" };
                        let track = LocalVideoTrack::create_video_track(name, RtcVideoSource::Native(capture.source.clone()));
                        let publication = local.publish_track(LocalTrack::Video(track.clone()), options).await?;
                        let preview = Running(tokio::spawn(read_video(track.rtc_track(), local.identity().to_string(), screen, media, sizes, changed)));
                        Ok::<_, anyhow::Error>((capture, publication.sid(), preview))
                    }.await;
                    let _ = tell.send(News::Sending(screen, started));
                });
            }
            Some(()) = changes.recv() => dirty = true,
            _ = redraw.tick(), if dirty || !engine.reactions.is_empty() => {
                dirty = false;
                engine.reactions.retain(|_, r| r.1 > now());
                if engine.links[&own_service].room.connection_state() == ConnectionState::Disconnected { break Err(anyhow::anyhow!("the call server closed the connection")); }
                engine.fit(&people);
                let fresh = engine.news(&people);
                if settings.calls.sounds && audio.is_some() && !view.deaf && let Some(chime) = fresh { crate::media::chime(chime, settings.calls.loudness); }
                view.people = engine.people(&people, view.mic);
                // It may be trying to get through again.
                view.connected = engine.links[&own_service].room.connection_state() == ConnectionState::Connected;
                publish(Some(view.clone()), None);
            }
        }
    };

    // Nothing more is heard or seen from here on, whatever the network does. The window doesn't wait for it either.
    track.mute();
    sending.clear();
    drop((keeper, older_keeper));
    publish(None, None);
    // Leave in Matrix first, so others stop expecting media from us.
    let (left, older_left) = tokio::join!(presence.depart(), async { match &older { Some(o) => o.depart().await, None => Ok(()) } });
    if let Err(e) = older_left { tracing::warn!("older apps may still see us in the call: {e:#}"); }
    let closing = engine.links.values().map(|link| link.room.close());
    let _ = tokio::time::timeout(Duration::from_secs(5), futures_util::future::join_all(closing)).await;
    drop(audio);
    outcome.and(left.context("couldn't tell the others you left"))
}

/// Hands an event on once it can be read. Keys come over another connection than messages, sometimes a moment later,
/// and nobody tells an event handler again when they do.
pub async fn opened<F: Future<Output = ()> + Send + 'static>(room: MatrixRoom, event: Raw<AnySyncTimelineEvent>, then: impl FnOnce(Raw<AnySyncTimelineEvent>) -> F + Send + 'static) {
    if event.get_field::<String>("type").ok().flatten().as_deref() != Some("m.room.encrypted") { return then(event).await; }
    // What is older has nothing to say about a call going on now.
    let sent = event.get_field::<u64>("origin_server_ts").ok().flatten().unwrap_or(0);
    if sent + 60_000 < now() { return; }
    tokio::spawn(async move {
        for wait in [100, 200, 400, 800, 1_600, 3_200, 6_400] {
            tokio::time::sleep(Duration::from_millis(wait)).await;
            let Ok(found) = room.decrypt_event(event.cast_ref_unchecked(), None).await else { continue };
            if found.kind.is_utd() { continue; }
            tracing::info!("an event had to wait for its key");
            return then(found.raw().clone()).await;
        }
        tracing::warn!("the key for an event in a call never came");
    });
}

/// How long a reaction stays over someone's picture.
const SHOWN_MS: u64 = 3_000;

fn hand(membership: &str) -> Value { json!({ "m.relates_to": { "rel_type": "m.annotation", "event_id": membership, "key": signal::HAND } }) }

async fn service_url(client: &Client) -> Result<Option<(String, Option<String>)>> {
    let usable = |found: Vec<_>| {
        let found: Vec<Value> = found.iter().filter_map(|t| serde_json::to_value(t).ok()).collect();
        // Others have to know whose homeserver to ask about a media server named directly.
        signal::address(&found).map(|(at, server)| if signal::is_media_server(&at) { (at, server.or_else(|| client.user_id().map(|u| u.server_name().to_string()))) } else { (at, None) })
    };
    if let Some(own) = client.discover_rtc_transports().await?.and_then(usable) { return Ok(Some(own)); }
    // Newer homeservers answer with an empty list when their call service is only named in the well-known file, and then nobody looks there.
    Ok(usable(client.well_known_rtc_transports().await?))
}

/// Everyone in the call, oldest first. Only current room members count.
async fn members(room: &MatrixRoom) -> Result<Vec<Member>> {
    let mut found = sticky_members(room);
    for event in room.get_state_events(StateEventType::CallMember).await? {
        let RawAnySyncOrStrippedState::Sync(raw) = event else { continue };
        let Ok(event) = serde_json::from_str::<Value>(raw.json().get()) else { continue };
        let Some(sender) = event["sender"].as_str() else { continue };
        let Some(mut member) = signal::parse_member(sender, &event["content"], event["origin_server_ts"].as_u64().unwrap_or(0), now()) else { continue };
        member.event_id = event["event_id"].as_str().unwrap_or_default().into();
        if !found.iter().any(|m| (&m.user_id, &m.device_id) == (&member.user_id, &member.device_id)) { found.push(member); }
    }
    let mut present = Vec::new();
    for member in found {
        let Ok(user) = UserId::parse(&member.user_id) else { continue };
        if room.get_member_no_sync(&user).await?.is_none_or(|m| *m.membership() == matrix_sdk::ruma::events::room::member::MembershipState::Join) { present.push(member); }
    }
    present.sort_by_key(|m| (m.created_ts, m.user_id.clone(), m.device_id.clone()));
    Ok(present)
}

/// Those who joined the newer way, as far as sync has told us.
pub fn sticky_members(room: &MatrixRoom) -> Vec<Member> {
    let mut found: Vec<Member> = room.sticky_events().live().into_iter().filter_map(|event| {
        let format = match event.key.event_type.to_string().as_str() { signal::STICKY_EVENT => Format::Sticky, signal::STICKY_DRAFT => Format::Draft, _ => return None };
        let content = event.raw().get_field::<Value>("content").ok()??;
        let sent = event.raw().get_field::<u64>("origin_server_ts").ok()??;
        let device = event.encryption_info().and_then(|i| i.sender_device.clone());
        let mut member = signal::parse_sticky(format, event.key.sender.as_str(), device.as_ref().map(|d| d.as_str()), &content, sent)?;
        member.event_id = event.event_id.to_string();
        Some(member)
    }).collect();
    // Someone who came back without having left is there once, as they are now.
    found.sort_by_key(|m| std::cmp::Reverse(m.created_ts));
    let mut seen = HashSet::new();
    found.retain(|m| seen.insert((m.user_id.clone(), m.device_id.clone())));
    found
}

/// A media server may only be reached over an encrypted connection, except next to a homeserver that is itself only for testing.
fn private(client: &Client, address: &str) -> bool {
    url::Url::parse(address).is_ok_and(|u| matches!(u.scheme(), "https" | "wss") || (matches!(u.scheme(), "http" | "ws") && client.homeserver().scheme() == "http"))
}

/// Access tokens must not follow a redirect to somewhere else.
fn web() -> reqwest::Client {
    let follow = reqwest::redirect::Policy::custom(|next| {
        let same = next.previous().last().is_some_and(|from| from.host_str() == next.url().host_str() && from.scheme() == next.url().scheme());
        if same && next.previous().len() < 4 { next.follow() } else { next.stop() }
    });
    reqwest::Client::builder().redirect(follow).connect_timeout(Duration::from_secs(10)).build().unwrap_or_default()
}

impl Engine {
    /// Takes note of a hand or a reaction. Each only counts for its sender.
    fn hear(&mut self, event: &Value, people: &[Member]) {
        let content = &event["content"];
        let (Some(sender), Some(id)) = (event["sender"].as_str(), event["event_id"].as_str()) else { return };
        let owns = |membership: &str| people.iter().any(|m| m.event_id == membership && m.user_id == sender);
        match event["type"].as_str().unwrap_or_default() {
            "m.reaction" => {
                let relation = &content["m.relates_to"];
                if relation["key"] == signal::HAND && let Some(membership) = relation["event_id"].as_str().filter(|m| owns(m)) && !self.lowered.contains(id) { self.hands.insert(membership.into(), id.into()); }
            }
            "m.room.redaction" => { let gone = content["redacts"].as_str().or_else(|| event["redacts"].as_str()); self.hands.retain(|_, raised| Some(raised.as_str()) != gone); if let Some(gone) = gone { self.lowered.insert(gone.into()); } }
            signal::REACTION_EVENT => if let Some((membership, emoji)) = signal::parse_reaction(content).filter(|r| owns(&r.0)) { self.reactions.insert(membership, (emoji, now() + SHOWN_MS)); },
            _ => {}
        }
    }

    /// Finds hands that were raised before we could hear of them.
    fn catch_up(&mut self, people: &[Member], said: &mpsc::UnboundedSender<Value>) {
        self.hands.retain(|membership, _| people.iter().any(|m| m.event_id == *membership));
        for member in people.iter().filter(|m| !m.event_id.is_empty()) {
            if !self.asked.insert(member.event_id.clone()) { continue; }
            let Ok(id) = matrix_sdk::ruma::EventId::parse(&member.event_id) else { continue };
            let (room, said) = (self.reach.room.clone(), said.clone());
            tokio::spawn(async move {
                let wanted = matrix_sdk::room::RelationsOptions { include_relations: matrix_sdk::room::IncludeRelations::RelationsOfType(matrix_sdk::ruma::events::relation::RelationType::Annotation), ..Default::default() };
                match room.relations(id, wanted).await {
                    Ok(found) => for event in found.chunk { if let Ok(event) = event.raw().deserialize_as_unchecked::<Value>() { let _ = said.send(event); } },
                    Err(e) => tracing::info!("couldn't look for raised hands: {e}"),
                }
            });
        }
    }

    /// Connects to the media servers others use, and leaves those nobody uses any more.
    fn link_up(&mut self, others: &[Member], own: &str, tell: &mpsc::UnboundedSender<News>) {
        let wanted: BTreeMap<&str, Option<&str>> = others.iter().filter_map(|m| Some((m.service_url.as_deref()?, m.server_name.as_deref()))).collect();
        self.failed.retain(|url, _| wanted.contains_key(url.as_str()));
        let unused: Vec<String> = self.links.keys().filter(|url| *url != own && !wanted.contains_key(url.as_str())).cloned().collect();
        for url in unused { if let Some(link) = self.links.remove(&url) { tokio::spawn(async move { let _ = link.room.close().await; }); } }
        for (url, server) in wanted {
            if self.links.contains_key(url) || self.opening.contains(url) || self.links.len() + self.opening.len() >= MOST_LINKS { continue; }
            if self.failed.get(url).is_some_and(|f| f.1 > Instant::now()) { continue; }
            self.opening.insert(url.to_owned());
            let (reach, tell, url, server) = (self.reach.clone(), tell.clone(), url.to_owned(), server.map(str::to_owned));
            tokio::spawn(async move { let made = reach.connect(&url, server.as_deref(), false).await; let _ = tell.send(News::Linked(url, made)); });
        }
    }

    /// Has the media server stop sending the screen someone shares now, or go on with it.
    fn hide(&mut self, members: &[Member], user: &str, device: &str, on: bool) {
        let identities: Vec<String> = members.iter().filter(|m| m.user_id == user && m.device_id == device).flat_map(Member::sfu_identities).collect();
        for person in self.links.values().flat_map(|l| l.room.remote_participants().into_values()).filter(|p| identities.iter().any(|i| i == p.identity().as_str())) {
            for (sid, publication) in person.track_publications().into_iter().filter(|(_, p)| p.source() == TrackSource::Screenshare) {
                if on { self.hidden.insert(sid); }
                // Asked for right away, as there may be no earlier picture that would give it a place in the window.
                else if self.hidden.remove(&sid) { self.told.remove(&sid); publication.set_enabled(true); }
            }
        }
    }

    /// Asks for pictures in the size they are drawn, and for none that are out of sight.
    fn fit(&mut self, members: &[Member]) {
        if let Some(shown) = &self.shown {
            let sizes = members.iter().flat_map(|m| [false, true].into_iter().filter_map(|screen| Some((*shown.get(&(m.user_id.clone(), m.device_id.clone(), screen))?, screen))).flat_map(|(width, screen)| m.sfu_identities().into_iter().map(move |i| ((i, screen), width)))).collect();
            *self.reach.sizes.lock().unwrap() = Some(sizes);
        }
        let quiet: HashSet<String> = members.iter().filter(|m| self.deaf || self.silenced.contains(&(m.user_id.clone(), m.device_id.clone()))).flat_map(Member::sfu_identities).collect();
        let loudness: HashMap<String, u32> = members.iter().filter_map(|m| Some((m, *self.loudness.get(&(m.user_id.clone(), m.device_id.clone()))?))).flat_map(|(m, percent)| m.sfu_identities().into_iter().map(move |i| (i, percent))).collect();
        let sizes = self.reach.sizes.lock().unwrap();
        for person in self.links.values().flat_map(|l| l.room.remote_participants().into_values()) {
            let identity = person.identity().to_string();
            let publications = person.track_publications();
            let unseen = publications.keys().any(|sid| self.hidden.contains(sid));
            for (sid, publication) in publications {
                match publication.track() {
                    Some(RemoteTrack::Audio(track)) => {
                        // The sound of a screen goes away with it.
                        let quiet = quiet.contains(&identity) || (unseen && publication.source() == TrackSource::ScreenshareAudio);
                        if track.is_enabled() == quiet { if track.is_enabled() { track.disable() } else { track.enable() } }
                        let (id, percent) = (track.rtc_track().id(), loudness.get(&identity).copied().unwrap_or(100));
                        if self.set.get(&id).copied().unwrap_or(100) != percent && webrtc_sys::audio_track::ffi::set_track_volume(&id, f64::from(percent) / 100.0) { self.set.insert(id, percent); }
                    }
                    Some(RemoteTrack::Video(_)) => {
                        let screen = publication.source() == TrackSource::Screenshare;
                        let hidden = self.hidden.contains(&sid);
                        if sizes.is_none() && !hidden { continue; }
                        let width = match sizes.as_ref().and_then(|s| s.get(&(identity.clone(), screen))) {
                            _ if hidden => 0,
                            Some(width) => *width,
                            // It gets a place once there is something to see.
                            None if self.reach.media.lock().unwrap().get(&identity).is_none_or(|m| if screen { m.screen.is_none() } else { m.video.is_none() }) => continue,
                            None => 0,
                        };
                        let before = self.told.insert(sid, width);
                        if before == Some(width) { continue; }
                        if (width > 0) != before.is_none_or(|b| b > 0) { publication.set_enabled(width > 0); }
                        if width > 0 { publication.update_video_dimensions(TrackDimension(width, width * 9 / 16)); }
                    }
                    None => { self.told.remove(&sid); }
                }
            }
        }
    }

    /// What happened since the last look that deserves a sound.
    fn news(&mut self, people: &[Member]) -> Option<Chime> {
        let there: HashSet<(String, String)> = people.iter().map(|m| (m.user_id.clone(), m.device_id.clone())).collect();
        let before = self.there.replace(there.clone());
        let hands = self.hands.keys().filter(|m| !self.raised.contains_key(*m)).cloned().collect::<Vec<_>>();
        self.raised.retain(|m, _| self.hands.contains_key(m));
        let up = !hands.is_empty();
        self.raised.extend(hands.into_iter().map(|m| (m, now())));
        let reactions: HashSet<String> = self.reactions.keys().cloned().collect();
        let reacted = reactions.iter().any(|r| !self.reacted.contains(r));
        self.reacted = reactions;
        // Where many come and go, it would never be quiet.
        let before = before.filter(|b| there.len() <= 8 && b.len() <= 8);
        if before.as_ref().is_some_and(|b| there.iter().any(|t| !b.contains(t))) { Some(Chime::Joined) }
        else if before.as_ref().is_some_and(|b| b.iter().any(|t| !there.contains(t))) { Some(Chime::Left) }
        else if up { Some(Chime::Hand) } else if reacted { Some(Chime::Reaction) } else { None }
    }

    /// Encrypts everything we publish from now on with this key. Tracks start
    /// at index 0 whatever the provider holds, so each one is told explicitly.
    fn use_key(&self, service: &str, (index, key): (u8, [u8; 16])) {
        let (Some(keys), Some(link)) = (&self.reach.keys, self.links.get(service)) else { return };
        let identity = link.room.local_participant().identity();
        keys.set_key(&identity, index.into(), key.to_vec());
        for ((owner, _), cryptor) in link.room.e2ee_manager().frame_cryptors() {
            if owner == identity { cryptor.set_key_index(index.into()); }
        }
    }

    fn people(&self, members: &[Member], mic: bool) -> Vec<Caller> {
        let media = self.reach.media.lock().unwrap();
        members.iter().map(|m| {
            let mut caller = Caller { user_id: m.user_id.clone(), device_id: m.device_id.clone(), hand: self.hands.contains_key(&m.event_id), hand_since: self.raised.get(&m.event_id).copied().unwrap_or(0), loudness: self.loudness.get(&(m.user_id.clone(), m.device_id.clone())).copied().unwrap_or(0), silenced: self.silenced.contains(&(m.user_id.clone(), m.device_id.clone())), reaction: self.reactions.get(&m.event_id).map(|r| r.0.clone()), ..Caller::default() };
            let mine = m.user_id == self.reach.me && m.device_id == self.reach.device;
            for identity in m.sfu_identities() {
                if let Some(found) = media.get(&identity) {
                    caller.locked |= found.locked;
                    caller.heard |= found.heard;
                    caller.open |= !found.open.is_empty();
                    caller.video = found.video.clone().or(caller.video);
                    caller.screen = found.screen.clone().or(caller.screen);
                }
                for link in self.links.values() {
                    if let Some(p) = link.room.remote_participants().get(&identity.clone().into()) {
                        caller.connected = true;
                        // Asked here, as the event about speakers only names those who just began.
                        caller.speaking |= p.is_speaking();
                        // Some clients mute a camera instead of withdrawing it.
                        let live = |source| p.track_publications().values().any(|t| t.source() == source && !t.is_muted());
                        caller.muted = !live(TrackSource::Microphone);
                        if !live(TrackSource::Camera) { caller.video = None; }
                        if !live(TrackSource::Screenshare) { caller.screen = None; }
                        caller.hidden |= p.track_publications().iter().any(|(sid, t)| self.hidden.contains(sid) && !t.is_muted());
                    }
                }
            }
            if caller.hidden { caller.screen = None; }
            if mine { caller.speaking = self.links.values().any(|l| l.room.local_participant().is_speaking()); caller.connected = true; caller.muted = !mic; caller.locked = false; }
            caller
        }).collect()
    }}

impl Reach {
    async fn token(&self, service: &str, server: Option<&str>, publisher: bool) -> Result<(String, String)> {
        if !private(&self.client, service) { bail!("its address isn't secure"); }
        if signal::is_media_server(service) {
            // Our own homeserver answers, or asks the one that runs the media server.
            let address = self.client.homeserver().join("_matrix/client/unstable/io.element.msc4195/rtc/livekit/get_token")?;
            let mut body = json!({ "url": service, "room_id": self.room.room_id(), "slot_id": signal::SLOT, "member_id": self.member_id });
            if let Some(server) = server.filter(|s| self.client.user_id().is_some_and(|u| u.server_name() != *s)) { body["server_name"] = server.into(); }
            let response = self.http.post(address).bearer_auth(self.client.access_token().context("not signed in")?).json(&body).timeout(Duration::from_secs(15)).send().await?;
            if !response.status().is_success() { bail!("the homeserver refused access to the media server ({})", response.status()); }
            let body: Value = response.json().await?;
            return Ok((service.into(), body["jwt"].as_str().context("no media token")?.into()));
        }
        let openid = self.client.account().request_openid_token().await?;
        let openid = json!({ "access_token": openid.access_token, "token_type": "Bearer", "matrix_server_name": openid.matrix_server_name, "expires_in": openid.expires_in.as_secs() });
        let room = self.room.room_id().as_str();
        let legacy = ("sfu/get", json!({ "room": room, "openid_token": openid, "device_id": self.device }));
        let current = ("get_token", json!({ "room_id": room, "slot_id": signal::SLOT, "openid_token": openid,
            "member": { "id": self.member_id, "claimed_user_id": self.me, "claimed_device_id": self.device } }));
        // Others look for us under the name that the older endpoint hands out; just listening works with either.
        let attempts = if publisher { vec![legacy] } else { vec![current, legacy] };
        let mut problem = String::new();
        for (path, body) in attempts {
            let response = self.http.post(format!("{service}/{path}")).json(&body).timeout(Duration::from_secs(15)).send().await?;
            let status = response.status();
            if status.is_success() {
                let body: Value = response.json().await?;
                let url = body["url"].as_str().context("no media server address")?;
                if !private(&self.client, url) { bail!("the media server's address isn't secure"); }
                return Ok((url.into(), body["jwt"].as_str().context("no media token")?.into()));
            }
            problem = format!("{status}");
        }
        bail!("the call service refused access ({problem})")
    }

    async fn connect(&self, service: &str, server: Option<&str>, publisher: bool) -> Result<Link> {
        let (url, jwt) = self.token(service, server, publisher).await?;
        let mut options = RoomOptions::default();
        options.dynacast = true;
        // In an encrypted call each track is looked at before it is asked for.
        let sealed = self.keys.is_some();
        options.auto_subscribe = !sealed;
        options.encryption = self.keys.clone().map(|key_provider| E2eeOptions { encryption_type: EncryptionType::Gcm, key_provider });
        let (room, mut events) = Room::connect(&url, &jwt, options).await.context("couldn't connect to the media server")?;
        let (media, sizes, changed) = (self.media.clone(), self.sizes.clone(), self.changed.clone());
        // The media server says which tracks are encrypted, and LiveKit plays the others as they are. Whoever runs
        // that server could put words into someone's mouth this way, so such tracks are refused.
        let refused = { let media = media.clone(); move |publication: &RemoteTrackPublication, participant: &RemoteParticipant| {
            let open = sealed && publication.encryption_type() == EncryptionType::None;
            let mut media = media.lock().unwrap();
            let entry = media.entry(participant.identity().to_string()).or_default();
            if open { entry.open.insert(publication.sid()); } else { entry.open.remove(&publication.sid()); }
            open
        } };
        let task = tokio::spawn(async move {
            // Frame streams don't end with their track, so each reader is
            // stopped by hand; otherwise the last picture would stay up.
            let mut readers: HashMap<TrackSid, Running> = HashMap::new();
            while let Some(event) = events.recv().await {
                match event {
                    RoomEvent::Connected { participants_with_tracks } => for (participant, publications) in participants_with_tracks {
                        for publication in publications { if !refused(&publication, &participant) && sealed { publication.set_subscribed(true); } }
                    },
                    RoomEvent::TrackPublished { publication, participant } => if !refused(&publication, &participant) && sealed { publication.set_subscribed(true); },
                    RoomEvent::TrackUnpublished { publication, participant } => { if let Some(m) = media.lock().unwrap().get_mut(participant.identity().as_str()) { m.open.remove(&publication.sid()); } }
                    // It may have been announced as something else.
                    RoomEvent::TrackSubscribed { track, publication, participant } if refused(&publication, &participant) => {
                        if let RemoteTrack::Audio(track) = track { track.disable(); }
                        publication.set_subscribed(false);
                    }
                    RoomEvent::TrackSubscribed { track: RemoteTrack::Video(track), publication, participant } => {
                        let reader = tokio::spawn(read_video(track.rtc_track(), participant.identity().to_string(), publication.source() == TrackSource::Screenshare, media.clone(), sizes.clone(), changed.clone()));
                        readers.insert(publication.sid(), Running(reader));
                    }
                    RoomEvent::TrackUnsubscribed { track: RemoteTrack::Video(_), publication, participant } => {
                        readers.remove(&publication.sid());
                        if let Some(m) = media.lock().unwrap().get_mut(participant.identity().as_str()) {
                            if publication.source() == TrackSource::Screenshare { m.screen = None } else { m.video = None }
                        }
                    }
                    RoomEvent::E2eeStateChanged { participant, state } => {
                        use livekit::webrtc::native::frame_cryptor::EncryptionState as E;
                        let locked = matches!(state, E::MissingKey | E::DecryptionFailed | E::EncryptionFailed | E::InternalError);
                        let mut media = media.lock().unwrap();
                        let entry = media.entry(participant.identity().to_string()).or_default();
                        entry.locked = locked;
                        entry.heard |= matches!(state, E::Ok);
                    }
                    RoomEvent::ParticipantDisconnected(p) => { media.lock().unwrap().remove(p.identity().as_str()); }
                    _ => {}
                }
                let _ = changed.send(());
            }
        });
        Ok(Link { room, _events: Running(task) })
    }

    /// Returns the members whose devices were reached.
    async fn send_key(&self, (index, key): (u8, [u8; 16]), to: &[Member]) -> Vec<Member> {
        let encryption = self.client.encryption();
        let mut targets = Vec::new();
        for member in to {
            let Ok(user) = UserId::parse(&member.user_id) else { continue };
            let mut device = encryption.get_device(&user, member.device_id.as_str().into()).await.ok().flatten();
            if device.is_none() {
                // Not seen before: ask the server about this user's devices.
                let _ = encryption.request_user_identity(&user).await;
                device = encryption.get_device(&user, member.device_id.as_str().into()).await.ok().flatten();
            }
            match device { Some(d) => targets.push((member.clone(), d)), None => tracing::warn!("no device known for {}", member.member_id) }
        }
        let mut reached = Vec::new();
        // Each kind of membership comes with its own kind of key message.
        let (new, old): (Vec<_>, Vec<_>) = targets.into_iter().partition(|(m, _)| m.format == Format::Sticky);
        for (format, event, targets) in [(Format::Sticky, signal::KEYS_STABLE, new), (Format::State, signal::KEYS_LEGACY, old)] {
            if targets.is_empty() { continue; }
            let message = signal::key_message(format, self.room.room_id().as_str(), &self.device, &self.member_id, index, &key);
            let Ok(content) = Raw::new(&message) else { continue };
            match encryption.encrypt_and_send_raw_to_device(targets.iter().map(|(_, d)| d).collect(), event, content.cast_unchecked(), if self.only_verified { CollectStrategy::OnlyTrustedDevices } else { CollectStrategy::AllDevices }).await {
                Ok(failed) => reached.extend(targets.into_iter().map(|(m, _)| m).filter(|m| !failed.iter().any(|(u, d)| *u == m.user_id && *d == m.device_id))),
                Err(e) => tracing::warn!("couldn't share the media key: {e}"),
            }
        }
        reached
    }
}

pub(super) async fn read_video(track: RtcVideoTrack, identity: String, screen: bool, media: Shared, sizes: Sizes, changed: mpsc::UnboundedSender<()>) {
    let mut frames = NativeVideoStream::new(track);
    let mut serial = 0;
    let store = |frame: Option<Arc<Frame>>| {
        let mut media = media.lock().unwrap();
        let entry = media.entry(identity.clone()).or_default();
        if screen { entry.screen = frame } else { entry.video = frame }
        let _ = changed.send(());
    };
    let place = (identity.clone(), screen);
    while let Some(frame) = frames.next().await {
        let wanted = sizes.lock().unwrap().as_ref().map(|s| s.get(&place).copied().unwrap_or(0));
        // Nobody looks at it. The first picture is kept, so that there is one to show at once.
        if wanted == Some(0) && serial > 0 { continue; }
        let (mut width, mut height) = (frame.buffer.width(), frame.buffer.height());
        if width == 0 || height == 0 { continue; }
        let target = wanted.filter(|w| *w > 0).unwrap_or(width);
        let mut pixels;
        // libyuv names formats by word, so ABGR is RGBA in memory.
        if target < width {
            // Shrinking first is much less work than converting every pixel.
            let small = (target.max(2), (u64::from(height) * u64::from(target) / u64::from(width)).max(2) as u32);
            let scaled = frame.buffer.to_i420().scale(small.0 as i32, small.1 as i32);
            (width, height) = small;
            pixels = vec![0; (width * height * 4) as usize];
            let ((y, u, v), (sy, su, sv)) = (scaled.data(), scaled.strides());
            livekit::webrtc::native::yuv_helper::i420_to_abgr(y, sy, u, su, v, sv, &mut pixels, width * 4, width as i32, height as i32);
        } else {
            pixels = vec![0; (width * height * 4) as usize];
            frame.buffer.to_argb(VideoFormatType::ABGR, &mut pixels, width * 4, width as i32, height as i32);
        }
        serial += 1;
        store(Some(Arc::new(Frame::new(serial, width, height, pixels))));
    }
    store(None);
}
