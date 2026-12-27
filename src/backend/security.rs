//! Verifying devices and people, and recovering message keys.
use super::Shared;
use crate::model::{Changed, Device, Recovery, Stage, Verify};
use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use matrix_sdk::{
    Client, encryption::{VerificationState, recovery::RecoveryState, verification::{QrVerification, QrVerificationState, SasState, SasVerification, Verification, VerificationRequest, VerificationRequestState}},
    ruma::{UserId, api::client::sync::sync_events::msc4186::request::E2EE, events::{key::verification::{VerificationMethod, request::ToDeviceKeyVerificationRequestEvent}, room::message::{MessageType, OriginalSyncRoomMessageEvent}}},
};
use std::{collections::BTreeSet, sync::{Arc, Mutex}, time::Duration};

/// The verification in progress; there is only ever one.
#[derive(Clone, Default)]
pub struct Active(Arc<Mutex<Option<Exchange>>>);

/// How it is made sure that nobody is in between.
#[derive(Clone)]
enum Check { Pictures(SasVerification), Code(QrVerification) }

type Exchange = (VerificationRequest, Option<Check>);

/// Our code can be scanned, but like Element on a computer we don't scan one ourselves.
fn methods() -> Vec<VerificationMethod> { vec![VerificationMethod::SasV1, VerificationMethod::QrCodeShowV1, VerificationMethod::ReciprocateV1] }

pub fn watch(client: &Client, shared: &Shared, active: &Active) -> Vec<super::Task> {
    let (a, s) = (active.clone(), shared.clone());
    client.add_event_handler(move |event: ToDeviceKeyVerificationRequestEvent, client: Client| { let (a, s) = (a.clone(), s.clone()); async move {
        if let Some(r) = client.encryption().get_verification_request(&event.sender, &event.content.transaction_id).await { a.begin(&client, r, &s); }
    }});
    let (a, s) = (active.clone(), shared.clone());
    client.add_event_handler(move |event: OriginalSyncRoomMessageEvent, client: Client| { let (a, s) = (a.clone(), s.clone()); async move {
        if let MessageType::VerificationRequest(_) = &event.content.msgtype
            && let Some(r) = client.encryption().get_verification_request(&event.sender, &event.event_id).await { a.begin(&client, r, &s); }
    }});
    let (mut trust, status) = (client.encryption().verification_state(), shared.clone());
    let (mut recovery, status2) = (Box::pin(client.encryption().recovery().state_stream()), shared.clone());
    let tell = move |state| status.update(|s| (s.verified, s.unverified) = (state == VerificationState::Verified, state == VerificationState::Unverified));
    tell(trust.get());
    vec![
        super::Task(tokio::spawn(async move { while let Some(state) = trust.next().await { tell(state); } })),
        super::Task(tokio::spawn(async move { while let Some(state) = recovery.next().await {
            let state = match state { RecoveryState::Unknown => Recovery::Unknown, RecoveryState::Enabled => Recovery::Enabled, RecoveryState::Disabled => Recovery::Disabled, RecoveryState::Incomplete => Recovery::Incomplete };
            status2.update(|s| s.recovery = state);
        } })),
        super::Task(tokio::spawn(sessions(client.clone(), shared.clone()))),
    ]
}

const KNOWN: &[u8] = b"tessera.known_sessions";

async fn known(client: &Client) -> Option<BTreeSet<String>> { serde_json::from_slice(&client.state_store().get_custom_value(KNOWN).await.ok()??).ok() }

async fn keep_known(client: &Client, ids: &BTreeSet<String>) -> Result<()> { client.state_store().set_custom_value(KNOWN, serde_json::to_vec(ids)?).await?; Ok(()) }

/// Looks for sessions of this account that weren't there before and that nobody has verified.
pub(super) async fn check_sessions(client: &Client, shared: &Shared) -> Result<()> {
    let own = client.user_id().context("not signed in")?;
    let listed = client.devices().await?.devices;
    let ids: BTreeSet<String> = listed.iter().map(|d| d.device_id.to_string()).collect();
    // Whatever is there when this one starts for the first time isn't news.
    let Some(before) = known(client).await else { return keep_known(client, &ids).await };
    let keys = client.encryption().get_user_devices(own).await?;
    let fine = |id: &str| before.contains(id) || client.device_id().is_some_and(|d| d == id) || keys.get(id.into()).is_some_and(|k| k.is_verified());
    keep_known(client, &ids.iter().filter(|id| fine(id)).cloned().collect()).await?;
    let fresh: Vec<Device> = listed.into_iter().filter(|d| !fine(d.device_id.as_str())).map(|d| Device { name: d.display_name.unwrap_or_default(), address: d.last_seen_ip.unwrap_or_default(), seen_ms: d.last_seen_ts.map_or(0, |t| t.0.into()), id: d.device_id.to_string(), ..Device::default() }).collect();
    shared.update(|s| s.new_devices = fresh);
    Ok(())
}

/// The user has seen these and has nothing against them.
pub(super) async fn accept_sessions(client: &Client, shared: &Shared) -> Result<()> {
    let mut ids = known(client).await.unwrap_or_default();
    shared.update(|s| ids.extend(s.new_devices.drain(..).map(|d| d.id)));
    keep_known(client, &ids).await
}

async fn sessions(client: Client, shared: Shared) {
    while let Err(e) = check_sessions(&client, &shared).await { tracing::info!("couldn't look for new sessions: {e:#}"); tokio::time::sleep(Duration::from_secs(60)).await; }
    let (Ok(news), Some(own)) = (client.encryption().devices_stream().await, client.user_id()) else { return };
    let mut news = Box::pin(news);
    while let Some(update) = news.next().await {
        if !update.new.contains_key(own) && !update.changed.contains_key(own) { continue; }
        // One that is being verified right after signing in needs no warning.
        tokio::time::sleep(Duration::from_secs(3)).await;
        if let Err(e) = check_sessions(&client, &shared).await { tracing::info!("couldn't look for new sessions: {e:#}"); }
    }
}

/// Watches whether someone in the room gets a new encryption identity, which may mean that somebody else reads along.
pub(super) async fn identities(room: matrix_sdk::Room, shared: Shared) {
    use matrix_sdk_base::crypto::IdentityState;
    let Ok(news) = room.subscribe_to_identity_status_changes().await.inspect_err(|e| tracing::warn!("identities can't be watched: {e}")) else { return };
    let mut news = Box::pin(news);
    while let Some(changes) = news.next().await {
        let mut found = Vec::new();
        for change in &changes {
            if !matches!(change.changed_to, IdentityState::PinViolation | IdentityState::VerificationViolation) { continue; }
            let member = room.get_member_no_sync(&change.user_id).await.ok().flatten();
            found.push(Changed { name: member.map_or_else(|| change.user_id.to_string(), |m| m.name().to_owned()), user_id: change.user_id.to_string(), verified: change.changed_to == IdentityState::VerificationViolation });
        }
        shared.update(|s| { s.changed.retain(|c| !changes.iter().any(|n| n.user_id == c.user_id)); s.changed.extend(found); });
    }
}

/// Goes on with someone's new identity. It isn't verified any more until they compare again.
pub(super) async fn accept_identity(client: &Client, user: &str) -> Result<()> {
    let identity = client.encryption().get_user_identity(&UserId::parse(user)?).await?.context("that person hasn't set up encryption yet")?;
    if identity.has_verification_violation() { identity.withdraw_verification().await?; } else { identity.pin().await?; }
    Ok(())
}

/// Sends the replies the encryption machine has ready. With a person, a verification runs through the room, and
/// the SDK would hold those replies until the encryption connection's next round, up to half a minute later.
async fn push(client: Client) {
    // The state changes just before its reply is queued.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut keys = E2EE::default();
    keys.enabled = true;
    let round = async { anyhow::Ok(client.sliding_sync("verify")?.with_e2ee_extension(keys).poll_timeout(Duration::ZERO).build().await?) }.await;
    match round {
        Ok(round) => if let Some(Err(e)) = Box::pin(round.sync()).next().await { tracing::warn!("verification replies: {e}"); },
        Err(e) => tracing::warn!("verification replies: {e:#}"),
    }
}

impl Active {
    /// Compares pictures with one of the user's other sessions, so that nobody can slip in one of their own.
    pub async fn request_session(&self, client: &Client, id: &str, shared: &Shared) -> Result<()> {
        let own = client.user_id().context("not signed in")?;
        let device = client.encryption().get_device(own, id.into()).await?.context("that session doesn't use encryption")?;
        self.begin(client, device.request_verification_with_methods(methods()).await?, shared);
        Ok(())
    }

    /// `None` verifies this session against the user's other ones.
    pub async fn request(&self, client: &Client, user: Option<String>, shared: &Shared) -> Result<()> {
        let user = match user { Some(u) => UserId::parse(u)?, None => client.user_id().context("not signed in")?.to_owned() };
        let identity = client.encryption().request_user_identity(&user).await?.context("that person hasn't set up encryption yet")?;
        self.begin(client, identity.request_verification_with_methods(methods()).await?, shared);
        Ok(())
    }

    fn begin(&self, client: &Client, request: VerificationRequest, shared: &Shared) {
        let mut slot = self.0.lock().unwrap();
        if let Some((current, _)) = &*slot && !current.is_done() && !current.is_cancelled() {
            // Busy with another one, which stays on screen.
            if current.flow_id() != request.flow_id() { tokio::spawn(async move { let _ = request.cancel().await; }); }
            return;
        }
        *slot = Some((request.clone(), None));
        drop(slot);
        let stage = if request.we_started() { Stage::Waiting } else { Stage::Asked };
        let who = if request.is_self_verification() { "your other session".to_owned() } else { request.other_user_id().to_string() };
        shared.update(|s| s.verify = Some(Verify { who, stage }));
        let (this, shared, client) = (self.clone(), shared.clone(), client.clone());
        let ours = request.is_self_verification();
        tokio::spawn(async move { match this.follow(&client, request, &shared).await {
            Ok(()) => if ours {
                // The signature takes a moment to come back.
                tokio::time::sleep(Duration::from_secs(1)).await;
                let _ = super::account::devices(&client, &shared).await;
                let _ = check_sessions(&client, &shared).await;
            },
            Err(e) => shared.update(|s| { s.verify = None; s.error = Some(format!("Verification failed: {e:#}")); }),
        } });
    }

    async fn follow(&self, client: &Client, request: VerificationRequest, shared: &Shared) -> Result<()> {
        let stage = |stage: Stage| shared.update(|s| if let Some(v) = &mut s.verify { v.stage = stage; });
        let mut changes = Box::pin(request.changes());
        let mut state = request.state();
        // What happens to our code, once there is one.
        let mut code = futures_util::stream::pending().boxed();
        let sas = loop {
            match state {
                // Without a device that can scan, only the pictures are left.
                VerificationRequestState::Ready { .. } => match request.generate_qr_code().await?.map(|qr| qr.to_bytes()).transpose()? {
                    Some(bytes) => stage(Stage::Show(super::link::code(&bytes)?)),
                    None => {
                        // Whoever asked usually starts, but Element on a computer waits for a click over there.
                        if !request.we_started() && let Ok(next) = tokio::time::timeout(Duration::from_millis(1_500), changes.next()).await {
                            state = next.context("the other side went away")?;
                            continue;
                        }
                        if request.start_sas().await?.is_none() && request.is_ready() { bail!("the other device can't compare pictures"); }
                    }
                },
                // Making a code already counts as choosing it, though either side can still change to the pictures.
                VerificationRequestState::Transitioned { verification: Verification::QrV1(qr) } => {
                    if let Some((_, slot)) = &mut *self.0.lock().unwrap() { *slot = Some(Check::Code(qr.clone())); }
                    code = qr.changes().boxed();
                }
                VerificationRequestState::Transitioned { verification: Verification::SasV1(sas) } => break sas,
                VerificationRequestState::Cancelled(info) => { stage(Stage::Cancelled(info.reason().to_owned())); return Ok(()); }
                VerificationRequestState::Done => { stage(Stage::Done); return Ok(()); }
                _ => {}
            }
            state = loop { tokio::select! {
                biased;
                next = changes.next() => break next.context("the other side went away")?,
                Some(now) = code.next() => {
                    tokio::spawn(push(client.clone()));
                    match now {
                        QrVerificationState::Scanned => stage(Stage::Scanned),
                        QrVerificationState::Confirmed => stage(Stage::Waiting),
                        QrVerificationState::Done { .. } => { stage(Stage::Done); return Ok(()); }
                        _ => {}
                    }
                }
            } };
        };
        if let Some((_, slot)) = &mut *self.0.lock().unwrap() { *slot = Some(Check::Pictures(sas.clone())); }
        if !sas.we_started() { sas.accept().await?; }
        let mut changes = Box::pin(sas.changes());
        let mut state = sas.state();
        loop {
            tokio::spawn(push(client.clone()));
            match state {
                SasState::KeysExchanged { decimals, .. } => stage(Stage::Compare(match sas.emoji() {
                    Some(emoji) => emoji.iter().map(|e| (e.symbol.to_owned(), e.description.to_owned())).collect(),
                    None => [decimals.0, decimals.1, decimals.2].iter().map(|n| (n.to_string(), String::new())).collect(),
                })),
                SasState::Confirmed => stage(Stage::Waiting),
                SasState::Done { .. } => { stage(Stage::Done); return Ok(()); }
                SasState::Cancelled(info) => { stage(Stage::Cancelled(info.reason().to_owned())); return Ok(()); }
                _ => {}
            }
            state = changes.next().await.context("the other side went away")?;
        }
    }

    pub async fn compare_instead(&self) -> Result<()> {
        let request = self.0.lock().unwrap().as_ref().map(|a| a.0.clone()).context("nothing to verify")?;
        request.start_sas().await?;
        Ok(())
    }

    pub async fn accept(&self, shared: &Shared) -> Result<()> {
        let request = self.0.lock().unwrap().as_ref().map(|a| a.0.clone()).context("nothing to verify")?;
        // From here on it goes by itself, so the button must not stay as if nothing had happened.
        let from = |from: Stage, to: Stage| shared.update(|s| if let Some(v) = &mut s.verify && v.stage == from { v.stage = to; });
        from(Stage::Asked, Stage::Waiting);
        // Said in the dialog, as it covers the place where errors are shown.
        if let Err(e) = request.accept_with_methods(methods()).await { tracing::warn!("couldn't accept a verification: {e}"); from(Stage::Waiting, Stage::Cancelled(e.to_string())); }
        Ok(())
    }

    pub async fn answer(&self, matches: bool) -> Result<()> {
        let Some(check) = self.0.lock().unwrap().as_ref().and_then(|a| a.1.clone()) else { bail!("nothing to compare") };
        match (check, matches) {
            (Check::Pictures(sas), true) => sas.confirm().await?,
            (Check::Pictures(sas), false) => sas.mismatch().await?,
            (Check::Code(qr), true) => qr.confirm().await?,
            (Check::Code(qr), false) => qr.cancel().await?,
        }
        Ok(())
    }

    pub async fn close(&self, shared: &Shared) -> Result<()> {
        let active = self.0.lock().unwrap().take();
        shared.update(|s| s.verify = None);
        if let Some((request, _)) = active && !request.is_done() && !request.is_cancelled() { request.cancel().await?; }
        Ok(())
    }
}
