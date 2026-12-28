//! Calls between two people, straight from one to the other. This is how
//! calls worked before call servers, and older apps still only know this way.
//! Reference: the VoIP module of the Matrix specification, version 1.
use super::{engine::{Control, Input, Publish, Running, Shared, Sizes, hardware, read_sound, read_video, switch}, video::{self, Capture, Kind}};
use crate::{model::{Call, Caller}, settings::{Calls, Settings}};
use anyhow::{Context, Result};
use livekit::{
    PlatformAudio, rtc_engine::lk_runtime::LkRuntime,
    webrtc::{
        audio_source::RtcAudioSource, ice_candidate::IceCandidate, media_stream_track::MediaStreamTrack, peer_connection::{AnswerOptions, OfferOptions, PeerConnection, PeerConnectionState, SignalingState},
        peer_connection_factory::{ContinualGatheringPolicy, IceServer, IceTransportsType, RtcConfiguration, native::PeerConnectionFactoryExt}, rtp_sender::RtpSender, session_description::{SdpType, SessionDescription},
    },
};
use matrix_sdk::{Client, Room};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::{Arc, Mutex}, time::{Duration, Instant}};
use tokio::sync::{broadcast, mpsc};

const LIFETIME_MS: u64 = 60_000;
const STREAMS: &str = "org.matrix.msc3077.sdp_stream_metadata";

/// Someone's invitation to a call.
#[derive(Clone, Debug)]
pub struct Offer { pub room: String, pub sender: String, pub call_id: String, party: Option<String>, sdp: String, pub video: bool, pub until: u64, streams: Value }

/// Reads an invitation; `None` if it is malformed or meant for someone else.
pub fn parse_offer(room: &str, me: &str, event: &Value, now: u64) -> Option<Offer> {
    let content = &event["content"];
    if content["invitee"].as_str().is_some_and(|i| i != me) || content["offer"]["type"] != "offer" { return None; }
    let sdp = content["offer"]["sdp"].as_str()?.to_owned();
    // A sender with a wrong clock or an endless lifetime can't make us ring on.
    let until = event["origin_server_ts"].as_u64()?.min(now) + content["lifetime"].as_u64()?.min(120_000);
    let video = sdp.lines().any(|l| l.starts_with("m=video "));
    Some(Offer { room: room.into(), sender: event["sender"].as_str()?.into(), call_id: content["call_id"].as_str()?.into(), party: content["party_id"].as_str().map(Into::into), sdp, video, until, streams: metadata(content) })
}

fn metadata(content: &Value) -> Value { if content[STREAMS].is_object() { content[STREAMS].clone() } else { content["sdp_stream_metadata"].clone() } }

/// Carries call events to the running call, and keeps what arrives before it.
#[derive(Clone)]
pub struct Line { live: broadcast::Sender<(String, Value)>, waiting: Arc<Mutex<Vec<(String, Value)>>> }

impl Default for Line { fn default() -> Self { Self { live: broadcast::channel(256).0, waiting: Arc::default() } } }

impl Line {
    pub fn heard(&self, room: &str, event: Value) {
        let mut waiting = self.waiting.lock().unwrap();
        waiting.push((room.into(), event.clone()));
        // Only the last few matter: those for a call that is still ringing.
        let excess = waiting.len().saturating_sub(100);
        waiting.drain(..excess);
        let _ = self.live.send((room.into(), event));
    }

    fn join(&self, room: &str, call_id: &str) -> (Vec<Value>, broadcast::Receiver<(String, Value)>) {
        let waiting = self.waiting.lock().unwrap();
        let early = waiting.iter().filter(|(r, e)| r == room && e["content"]["call_id"] == call_id && e["type"] != "m.call.invite").map(|w| w.1.clone()).collect();
        (early, self.live.subscribe())
    }
}

/// `offer` is the invitation to answer; without one we do the inviting.
#[allow(clippy::too_many_arguments)]
pub fn start(client: Client, room: Room, line: Line, offer: Option<Offer>, video: bool, input: Input, settings: Settings, publish: Publish) -> mpsc::UnboundedSender<Control> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let show = publish.clone();
        let error = super::finish(async move {
            let mut offer = offer;
            // If both called at once, theirs goes on.
            while let Some(theirs) = run(&client, &room, &line, offer.take(), video, &input, settings.clone(), &mut rx, &show).await? { offer = Some(theirs); }
            Ok(())
        }).await;
        publish(None, error);
    });
    tx
}

pub async fn reject(room: &Room, call_id: &str) -> Result<()> {
    let party = room.client().device_id().context("not signed in")?.to_string();
    room.send_raw("m.call.reject", json!({ "call_id": call_id, "party_id": party, "version": "1" })).await?;
    Ok(())
}

/// Closes the connection however the call ends.
struct Peer(PeerConnection);
impl Drop for Peer { fn drop(&mut self) { self.0.close(); } }

enum Heard { Candidate(IceCandidate), Track(MediaStreamTrack, Vec<String>), State(PeerConnectionState), Changed, Captured(bool, Result<Capture>), /** The camera or the screen ended by itself, and why. */ Over(bool, String) }

#[allow(clippy::too_many_arguments)]
async fn run(client: &Client, room: &Room, line: &Line, offer: Option<Offer>, with_video: bool, input: &Input, mut settings: Settings, control: &mut mpsc::UnboundedReceiver<Control>, publish: &Publish) -> Result<Option<Offer>> {
    let me = client.user_id().context("not signed in")?.to_string();
    let party = client.device_id().context("not signed in")?.to_string();
    let call_id = offer.as_ref().map_or_else(|| format!("{:016x}{:016x}", rand::random::<u64>(), rand::random::<u64>()), |o| o.call_id.clone());
    let inbound = offer.is_some();
    let mut view = Call { room: room.room_id().to_string(), direct: true, mic: true, encrypted: room.latest_encryption_state().await?.is_encrypted(), ..Call::default() };
    view.people = vec![Caller { user_id: me.clone(), device_id: party.clone(), connected: true, ..Caller::default() }];
    publish(Some(view.clone()), None);
    let (early, mut events) = line.join(room.room_id().as_str(), &call_id);

    let mut config = RtcConfiguration::default();
    config.continual_gathering_policy = ContinualGatheringPolicy::GatherOnce;
    match client.send(matrix_sdk::ruma::api::client::voip::get_turn_server_info::v3::Request::new()).await {
        Ok(turn) if !turn.uris.is_empty() => config.ice_servers.push(IceServer { urls: turn.uris, username: turn.username, password: turn.password }),
        Ok(_) => {}
        Err(e) => tracing::info!("no relay for direct calls: {e}"),
    }
    if settings.relay_only {
        // Otherwise both sides learn each other's address.
        anyhow::ensure!(!config.ice_servers.is_empty(), "your server has no relay for direct calls, and the settings don't allow them without one");
        config.ice_transport_type = IceTransportsType::Relay;
    }
    let runtime = LkRuntime::instance();
    // Dropping `audio` turns the microphone and speakers off again.
    let (track, audio) = match input {
        Input::Microphone => { let audio = PlatformAudio::new().context("no audio device")?; switch(&audio, &settings); (runtime.pc_factory().create_device_audio_track("microphone"), Some(audio)) }
        Input::Synthetic(RtcAudioSource::Native(source)) => (runtime.pc_factory().create_audio_track("microphone", source.clone()), None),
        Input::Synthetic(_) => anyhow::bail!("unsupported sound source"),
    };
    let synthetic = audio.is_none();
    if !synthetic { let found = tokio::task::spawn_blocking(hardware).await.unwrap_or_default(); (view.microphones, view.speakers, view.cameras, view.screens) = (found.microphones, found.speakers, found.cameras, found.screens); }

    let peer = Peer(runtime.pc_factory().create_peer_connection(config)?);
    let pc = &peer.0;
    let (heard, mut hearing) = mpsc::unbounded_channel();
    pc.on_ice_candidate(Some(Box::new({ let tx = heard.clone(); move |c| { let _ = tx.send(Heard::Candidate(c)); } })));
    pc.on_connection_state_change(Some(Box::new({ let tx = heard.clone(); move |s| { let _ = tx.send(Heard::State(s)); } })));
    pc.on_track(Some(Box::new({ let tx = heard.clone(); move |e| { let _ = tx.send(Heard::Track(e.track, e.streams.iter().map(|s| s.id()).collect())); } })));
    let stream = format!("tessera-{:08x}", rand::random::<u32>());
    pc.add_track(MediaStreamTrack::Audio(track.clone()), &[&stream])?;

    // A shared screen is a stream of its own, so that the other side can tell it from the camera.
    let screen_stream = format!("{stream}-screen");
    let capture = |screen: bool, path: String, wishes: Calls| {
        let (tx, kind) = (heard.clone(), if synthetic { Kind::Pattern } else if screen { Kind::Screen } else { Kind::Camera });
        tokio::task::spawn_blocking(move || { let _ = tx.send(Heard::Captured(screen, video::start(kind, &path, &wishes))); });
    };
    let picture = |screen: bool, mut capture: Capture| -> Result<(Capture, RtpSender, Running)> {
        let tx = heard.clone();
        capture.when_over(move |why| { let _ = tx.send(Heard::Over(screen, why)); });
        let video = runtime.pc_factory().create_video_track(if screen { "screen" } else { "camera" }, capture.source.clone());
        let sender = pc.add_track(MediaStreamTrack::Video(video.clone()), &[if screen { &screen_stream } else { &stream }])?;
        Ok((capture, sender, Running(tokio::spawn(async move { let _keep = video; std::future::pending::<()>().await }))))
    };
    let mut pictures: HashMap<bool, (Capture, RtpSender, Running)> = HashMap::new();
    let mut wanted = HashMap::from([(false, with_video), (true, false)]);
    if with_video {
        let (path, wishes, kind) = (settings.camera.clone(), settings.calls.clone(), if synthetic { Kind::Pattern } else { Kind::Camera });
        match tokio::task::spawn_blocking(move || video::start(kind, &path, &wishes)).await?.and_then(|c| picture(false, c)) {
            Ok(started) => { pictures.insert(false, started); view.camera = true; }
            Err(e) => { wanted.insert(false, false); publish(Some(view.clone()), Some(format!("{e:#}"))); }
        }
    }

    let say = async |kind: &str, mut content: Value| -> Result<()> {
        content["call_id"] = call_id.as_str().into();
        content["party_id"] = party.as_str().into();
        content["version"] = "1".into();
        room.send_raw(kind, content).await?;
        Ok(())
    };
    let about = |view: &Call| {
        let mut streams = json!({ &stream: { "purpose": "m.usermedia", "audio_muted": !view.mic, "video_muted": !view.camera } });
        if view.sharing { streams[&screen_stream] = json!({ "purpose": "m.screenshare", "audio_muted": true, "video_muted": false }); }
        streams
    };
    // Unset, so every direction stays as the tracks made it.
    let options = || OfferOptions { ice_restart: false, offer_to_receive_audio: None, offer_to_receive_video: None };

    let mut other = offer.as_ref().map(|o| (o.sender.clone(), o.party.clone()));
    let mut streams = offer.as_ref().map(|o| o.streams.clone()).unwrap_or_default();
    // Candidates are only useful once the other side is known.
    let mut held: Vec<IceCandidate> = Vec::new();
    if let Some(offer) = &offer {
        pc.set_remote_description(SessionDescription::parse(&offer.sdp, SdpType::Offer)?).await?;
        let answer = pc.create_answer(AnswerOptions::default()).await?;
        pc.set_local_description(answer.clone()).await?;
        say("m.call.answer", json!({ "answer": { "type": "answer", "sdp": answer.to_string() }, STREAMS: about(&view) })).await?;
    } else {
        let offer = pc.create_offer(options()).await?;
        pc.set_local_description(offer.clone()).await?;
        say("m.call.invite", json!({ "lifetime": LIFETIME_MS, "offer": { "type": "offer", "sdp": offer.to_string() }, STREAMS: about(&view) })).await?;
    }

    let media = Shared::default();
    // Whether the user doesn't want to see the screen the other one shares now.
    let (sizes, mut hidden) = (Sizes::default(), false);
    let (changed, mut changes) = mpsc::unbounded_channel::<()>();
    { let heard = heard.clone(); tokio::spawn(async move { while changes.recv().await.is_some() { let _ = heard.send(Heard::Changed); } }); }
    // Video by the stream it belongs to.
    let mut readers: HashMap<String, Running> = HashMap::new();
    // What they say, and how loud it is played.
    let (mut their_sound, mut loudness) = (None::<livekit::webrtc::audio_track::RtcAudioTrack>, 0);
    let mut found: Vec<IceCandidate> = Vec::new();
    let begun = Instant::now();
    let mut flush = tokio::time::interval(Duration::from_millis(500));
    let mut redraw = tokio::time::interval(Duration::from_millis(33));
    let (mut dirty, mut answered, mut broken, mut changed_tracks) = (true, inbound, None::<Instant>, false);
    let mut early = early.into_iter();

    let outcome: Result<(Option<Offer>, Option<&str>)> = async { loop {
        let event = if let Some(event) = early.next() { Some(event) } else { tokio::select! {
            command = control.recv() => {
                match command {
                    None | Some(Control::Leave) => break Ok((None, Some("user_hangup"))),
                    Some(Control::Microphone(on)) => { track.set_enabled(on && !view.held); view.mic = on; }
                    Some(control @ (Control::Camera(on) | Control::Screen { on, .. })) => {
                        let (screen, path) = match control { Control::Screen { source, .. } => (true, source), _ => (false, settings.camera.clone()) };
                        if wanted.insert(screen, on) == Some(on) { continue; }
                        if on { capture(screen, path, settings.calls.clone()); continue; }
                        if let Some((_, sender, _)) = pictures.remove(&screen) { pc.remove_track(sender)?; changed_tracks = true; }
                        if screen { view.sharing = false; } else { view.camera = false; }
                    }
                    Some(Control::Devices(new)) => {
                        let other_camera = new.camera != settings.camera || new.calls.background != settings.calls.background || new.calls.camera != settings.calls.camera;
                        settings = new;
                        if let Some(audio) = &audio { switch(audio, &settings); }
                        if other_camera && pictures.contains_key(&false) { publish(Some(view.clone()), Some("Turn the camera off and on to use the new choice.".into())); }
                        continue;
                    }
                    Some(Control::Hold(on)) => {
                        if !answered || view.held == on { continue; }
                        view.held = on;
                        track.set_enabled(view.mic && !on);
                        changed_tracks = true;
                    }
                    Some(Control::Deafen(on)) => { view.deaf = on; if let Some(sound) = &their_sound { sound.set_enabled(!on); } }
                    Some(Control::Loudness { percent, .. }) => {
                        loudness = percent.min(200);
                        if let Some(sound) = &their_sound { webrtc_sys::audio_track::ffi::set_track_volume(&sound.id(), f64::from(loudness) / 100.0); }
                    }
                    // Without a server in between it keeps coming, but no more work goes into it.
                    Some(Control::HideScreen { on, .. }) => {
                        hidden = on;
                        *sizes.lock().unwrap() = on.then(|| HashMap::from([(("other".into(), false), u32::MAX), (("other".into(), true), 0)]));
                    }
                    Some(Control::Hand(_) | Control::Reaction(_) | Control::Shown(_) | Control::Silence { .. }) => continue,
                }
                if answered { say("m.call.sdp_stream_metadata_changed", json!({ STREAMS: about(&view) })).await?; }
                dirty = true;
                None
            }
            event = events.recv() => match event { Ok((place, event)) if place == view.room => Some(event), Err(broadcast::error::RecvError::Closed) => break Ok((None, None)), _ => None },
            Some(news) = hearing.recv() => {
                match news {
                    Heard::Candidate(c) => found.push(c),
                    Heard::State(PeerConnectionState::Connected) => { view.connected = true; broken = None; }
                    Heard::State(PeerConnectionState::Failed) => break Ok((None, Some("ice_failed"))),
                    Heard::State(PeerConnectionState::Disconnected) => broken = Some(Instant::now()),
                    Heard::Track(MediaStreamTrack::Video(track), ids) => {
                        let id = ids.into_iter().next().unwrap_or_default();
                        let screen = streams[&id]["purpose"] == "m.screenshare";
                        readers.insert(id.clone(), Running(tokio::spawn(read_video(track, "other".into(), screen, media.clone(), sizes.clone(), changed.clone()))));
                    }
                    Heard::Track(MediaStreamTrack::Audio(track), _) => {
                        track.set_enabled(!view.deaf);
                        if loudness != 0 { webrtc_sys::audio_track::ffi::set_track_volume(&track.id(), f64::from(loudness) / 100.0); }
                        their_sound = Some(track.clone());
                        readers.insert("sound".into(), Running(tokio::spawn(read_sound(track, "other".into(), media.clone(), changed.clone())))); }
                    Heard::Over(screen, why) => if let Some((_, sender, _)) = pictures.remove(&screen) {
                        pc.remove_track(sender)?;
                        changed_tracks = true;
                        wanted.insert(screen, false);
                        if screen { view.sharing = false; } else { view.camera = false; }
                        publish(Some(view.clone()), Some(why));
                    },
                    Heard::Captured(screen, started) => {
                        // Switched off again in the meantime.
                        if !wanted[&screen] || pictures.contains_key(&screen) { continue; }
                        match started.and_then(|c| picture(screen, c)) {
                            Ok(started) => { pictures.insert(screen, started); if screen { view.sharing = true; } else { view.camera = true; } changed_tracks = true; }
                            Err(e) => { wanted.insert(screen, false); publish(Some(view.clone()), Some(format!("{e:#}"))); }
                        }
                    }
                    _ => {}
                }
                dirty = true;
                None
            }
            _ = flush.tick() => {
                if !found.is_empty() {
                    let list: Vec<Value> = found.drain(..).map(|c| json!({ "candidate": c.candidate(), "sdpMid": c.sdp_mid(), "sdpMLineIndex": c.sdp_mline_index() })).collect();
                    say("m.call.candidates", json!({ "candidates": list })).await?;
                }
                // Waits for an earlier change to be settled first.
                if changed_tracks && answered && pc.signaling_state() == SignalingState::Stable {
                    changed_tracks = false;
                    let offer = waiting(pc.create_offer(options()).await?, view.held)?;
                    pc.set_local_description(offer.clone()).await?;
                    say("m.call.negotiate", json!({ "lifetime": LIFETIME_MS, "description": { "type": "offer", "sdp": offer.to_string() }, STREAMS: about(&view) })).await?;
                }
                if !answered && begun.elapsed().as_millis() as u64 > LIFETIME_MS { break Ok((None, Some("invite_timeout"))); }
                if broken.is_some_and(|b| b.elapsed() > Duration::from_secs(20)) || (answered && !view.connected && begun.elapsed() > Duration::from_secs(120)) { break Ok((None, Some("ice_timeout"))); }
                None
            }
            _ = redraw.tick(), if dirty => {
                dirty = false;
                view.people.truncate(1);
                (view.people[0].muted, view.people[0].video) = (!view.mic, None);
                if let Some((user, device)) = other.as_ref().filter(|_| answered) {
                    let shown = media.lock().unwrap().get("other").map(|m| (m.video.clone(), m.screen.clone(), m.heard, m.speaking)).unwrap_or_default();
                    let usual = streams.as_object().and_then(|s| s.values().find(|s| s["purpose"] != "m.screenshare")).cloned().unwrap_or_default();
                    view.people.push(Caller { user_id: user.clone(), device_id: device.clone().unwrap_or_default(), connected: view.connected, muted: usual["audio_muted"] == true, video: shown.0.filter(|_| usual["video_muted"] != true), hidden: hidden && shown.1.is_some(), screen: shown.1.filter(|_| !hidden), loudness, heard: shown.2, speaking: shown.3 && usual["audio_muted"] != true, ..Caller::default() });
                }
                publish(Some(view.clone()), None);
                None
            }
        } };
        let Some(event) = event else { continue };
        let (kind, content) = (event["type"].as_str().unwrap_or_default(), &event["content"]);
        let sender = event["sender"].as_str().unwrap_or_default();
        let from = content["party_id"].as_str().map(str::to_owned);
        if kind == "m.call.invite" {
            // Both sides called; the smaller id wins, as both of them know.
            if !answered && sender != me && let Some(theirs) = parse_offer(&view.room, &me, &event, now()) && theirs.call_id < call_id { break Ok((Some(theirs), Some("replaced"))); }
            continue;
        }
        if content["call_id"] != call_id.as_str() || (sender == me && from.as_deref() == Some(&party)) { continue; }
        if sender == me {
            // Another of our devices took it.
            if inbound && matches!(kind, "m.call.answer" | "m.call.reject") { break Ok((None, None)); }
            continue;
        }
        if let Some((user, device)) = &other && (user != sender || (device.is_some() && *device != from)) { continue; }
        match kind {
            "m.call.answer" if !answered && !inbound => {
                other = Some((sender.into(), from.clone()));
                streams = metadata(content);
                pc.set_remote_description(SessionDescription::parse(content["answer"]["sdp"].as_str().context("an answer without content")?, SdpType::Answer)?).await?;
                answered = true;
                say("m.call.select_answer", json!({ "selected_party_id": from })).await?;
                for c in held.drain(..) { let _ = pc.add_ice_candidate(c).await; }
            }
            "m.call.candidates" => for c in content["candidates"].as_array().into_iter().flatten() {
                // An empty one only says that there are no more.
                let Some(line) = c["candidate"].as_str().filter(|l| !l.is_empty()) else { continue };
                let Ok(candidate) = IceCandidate::parse(c["sdpMid"].as_str().unwrap_or_default(), c["sdpMLineIndex"].as_i64().unwrap_or(0) as i32, line) else { continue };
                if answered { if let Err(e) = pc.add_ice_candidate(candidate).await { tracing::info!("unusable candidate: {e}"); } } else { held.push(candidate); }
            },
            "m.call.negotiate" => {
                let description = &content["description"];
                let sdp = description["sdp"].as_str().unwrap_or_default();
                if metadata(content).is_object() { streams = metadata(content); }
                if description["type"] == "offer" {
                    // When both change something at once, the one who was called gives way.
                    if pc.signaling_state() != SignalingState::Stable { tracing::info!("ignored a change that crossed ours"); continue; }
                    view.waiting = makes_wait(sdp);
                    pc.set_remote_description(SessionDescription::parse(sdp, SdpType::Offer)?).await?;
                    let answer = waiting(pc.create_answer(AnswerOptions::default()).await?, view.held)?;
                    pc.set_local_description(answer.clone()).await?;
                    say("m.call.negotiate", json!({ "lifetime": LIFETIME_MS, "description": { "type": "answer", "sdp": answer.to_string() }, STREAMS: about(&view) })).await?;
                } else if pc.signaling_state() == SignalingState::HaveLocalOffer { pc.set_remote_description(SessionDescription::parse(sdp, SdpType::Answer)?).await?; }
            }
            "m.call.sdp_stream_metadata_changed" | "org.matrix.call.sdp_stream_metadata_changed" => streams = metadata(content),
            "m.call.select_answer" if inbound && content["selected_party_id"] != party.as_str() => break Ok((None, None)),
            "m.call.hangup" => break Ok((None, None)),
            "m.call.reject" if !answered => break Err(anyhow::anyhow!("they declined")),
            _ => {}
        }
        // They stopped sharing their screen.
        if streams.as_object().is_some_and(|s| !s.values().any(|s| s["purpose"] == "m.screenshare")) && let Some(m) = media.lock().unwrap().get_mut("other") && m.screen.take().is_some() {
            readers.retain(|id, _| id == "sound" || !streams[id].is_null());
            // The next one is shown again.
            hidden = false;
            *sizes.lock().unwrap() = None;
        }
        dirty = true;
    } }.await;

    // Tell them unless they told us, also if something went wrong here.
    let reason = match &outcome { Ok((_, reason)) => *reason, Err(_) if answered => Some("unknown_error"), Err(_) => None };
    if let Some(reason) = reason && let Err(e) = say("m.call.hangup", json!({ "reason": reason })).await { tracing::warn!("couldn't hang up: {e:#}"); }
    match outcome? { (_, Some("invite_timeout")) => anyhow::bail!("nobody answered"), (_, Some("ice_failed" | "ice_timeout")) => anyhow::bail!("no connection could be made"), (theirs, _) => Ok(theirs) }
}

/// While the other one waits, we say that we only send, and then send silence. That is how Element does it, too.
fn waiting(description: SessionDescription, held: bool) -> Result<SessionDescription> {
    if !held { return Ok(description); }
    let sdp = description.to_string().split("\r\n").map(|l| match l { "a=sendrecv" => "a=sendonly", "a=recvonly" => "a=inactive", other => other }).collect::<Vec<_>>().join("\r\n");
    Ok(SessionDescription::parse(&sdp, description.sdp_type())?)
}

/// Whether someone's offer takes nothing from us in any of its parts.
fn makes_wait(sdp: &str) -> bool {
    let mut parts = sdp.split("\nm=").skip(1).filter(|p| !p.split_whitespace().nth(1).is_some_and(|port| port == "0")).peekable();
    parts.peek().is_some() && parts.all(|p| p.lines().any(|l| matches!(l, "a=sendonly" | "a=inactive")))
}

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }

#[cfg(test)]
mod tests {
    use super::*;

    fn invite() -> Value { json!({ "type": "m.call.invite", "sender": "@b:x", "origin_server_ts": 1_000, "content": { "call_id": "c", "party_id": "P", "version": "1", "lifetime": 60_000, "offer": { "type": "offer", "sdp": "v=0\r\nm=audio 9\r\nm=video 9\r\n" } } }) }

    #[test]
    fn invitations_are_checked() {
        let offer = parse_offer("!r:x", "@a:x", &invite(), 2_000).unwrap();
        assert!(offer.video && offer.until == 61_000 && offer.party.as_deref() == Some("P"));
        let mut other = invite();
        other["content"]["invitee"] = "@c:x".into();
        assert!(parse_offer("!r:x", "@a:x", &other, 2_000).is_none());
        let mut endless = invite();
        (endless["content"]["lifetime"], endless["origin_server_ts"]) = (u64::MAX.into(), 9_000_000.into());
        assert_eq!(parse_offer("!r:x", "@a:x", &endless, 2_000).unwrap().until, 122_000);
    }

    #[test]
    fn someone_can_be_made_to_wait() {
        let sdp = |way: &str, other: &str| format!("v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\nc=IN IP4 0.0.0.0\r\na={way}\r\na=mid:0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\nc=IN IP4 0.0.0.0\r\na={other}\r\na=mid:1\r\n");
        assert!(makes_wait(&sdp("sendonly", "inactive")));
        assert!(!makes_wait(&sdp("sendonly", "sendrecv")) && !makes_wait("v=0\r\n"));
        // A part that was given up says nothing.
        assert!(makes_wait(&sdp("sendonly", "sendrecv").replace("m=video 9", "m=video 0")));
    }

    #[test]
    fn candidates_that_came_early_are_kept() {
        let line = Line::default();
        let candidate = |call: &str| json!({ "type": "m.call.candidates", "content": { "call_id": call } });
        for i in 0..150 { line.heard("!r:x", candidate(if i > 140 { "c" } else { "old" })); }
        line.heard("!r:x", invite());
        assert_eq!(line.join("!r:x", "c").0.len(), 9);
        assert!(line.join("!other:x", "c").0.is_empty() && line.waiting.lock().unwrap().len() == 100);
    }
}
