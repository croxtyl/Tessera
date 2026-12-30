//! What is known about people besides their names: whether they are around, and whether their keys were compared.
use super::Shared;
use crate::model::{Around, Presence, State, now_ms};
use futures_util::StreamExt;
use matrix_sdk::{Client, ruma::{UserId, presence::PresenceState}};
use std::{collections::{BTreeSet, HashMap, HashSet}, time::{Duration, Instant}};

/// So many conversations with one person, and so many people in the open room, are asked about.
const MOST: usize = 30;
const AGAIN: Duration = Duration::from_secs(55);
/// Many servers don't tell, and some don't tell about everybody.
const LATER: Duration = Duration::from_secs(600);
/// Servers take someone for gone after half a minute without a sign.
const SIGN: Duration = Duration::from_secs(25);
/// Who hasn't looked at the window for this long isn't there any more.
const AWAY: Duration = Duration::from_secs(180);

async fn ask(client: Client, user: String) -> Option<Option<Presence>> {
    let found = client.fetch_presence(&UserId::parse(&user).ok()?).await.ok()?;
    #[allow(deprecated)]
    let (said, active) = (found.status_msg.map(|m| m.trim().to_owned()).unwrap_or_default(), found.currently_active == Some(true));
    let state = match found.presence { PresenceState::Online => Around::Online, PresenceState::Unavailable if active => Around::Online, PresenceState::Unavailable => Around::Away, _ => Around::Offline };
    // A server that keeps no record says this about everybody.
    if state == Around::Offline && found.last_active_ago.is_none() && said.is_empty() { return Some(None); }
    // Whole minutes, so that it stays the same from one answer to the next.
    let seen = found.last_active_ago.map_or(0, |ago| now_ms().saturating_sub(ago.as_millis() as u64) / 60_000 * 60_000);
    Some(Some(Presence { state, said, seen_ms: if state == Around::Online { 0 } else { seen } }))
}

fn wanted(s: &State) -> BTreeSet<String> {
    let partners = s.rooms.iter().filter_map(|r| r.partner.clone()).take(MOST);
    let here = s.members.iter().filter(|m| !m.invited).map(|m| m.user_id.clone());
    let here: Vec<String> = if s.members.len() <= MOST { here.collect() } else { Vec::new() };
    partners.chain(here).chain([s.me.user_id.clone()]).collect()
}

/// Asks once a minute who is around, while somebody looks at the window. The kind of sync used here doesn't tell.
pub async fn around(client: Client, shared: Shared) {
    let mut news = shared.people.subscribe();
    let mut focus = shared.focus.subscribe();
    let mut due: HashMap<String, Instant> = HashMap::new();
    loop {
        let (people, used) = { let s = shared.state.lock().unwrap(); (wanted(&s), s.focused || shared.silent) };
        if !used { super::used(&mut focus, true).await; continue; }
        news.borrow_and_update();
        due.retain(|user, _| people.contains(user));
        let now = Instant::now();
        let ask_for: Vec<String> = people.iter().filter(|u| due.get(*u).is_none_or(|d| *d <= now)).cloned().collect();
        let answers: Vec<_> = futures_util::stream::iter(ask_for).map(|user| { let client = client.clone(); async move { (user.clone(), ask(client, user).await) } }).buffer_unordered(4).collect().await;
        for (user, answer) in &answers { due.insert(user.clone(), Instant::now() + if answer.is_some() { AGAIN } else { LATER }); }
        shared.change(|s| {
            let before = s.presence.clone();
            s.presence.retain(|user, _| people.contains(user));
            for (user, answer) in answers { match answer { Some(Some(found)) => { s.presence.insert(user, found); } _ => { s.presence.remove(&user); } } }
            s.presence != before
        });
        tokio::select! { () = tokio::time::sleep(Duration::from_secs(60)) => {} _ = news.changed() => tokio::time::sleep(Duration::from_millis(300)).await }
    }
}

/// Tells the others that the user is around, unless they don't want that.
pub async fn tell(client: Client, shared: Shared) {
    let Some(me) = client.user_id().map(ToString::to_string) else { return };
    let (mut looked, mut told, mut on_air) = (None::<Instant>, None::<Instant>, false);
    let mut focus = shared.focus.subscribe();
    loop {
        // Nothing to tell until somebody is back.
        if looked.is_none_or(|l| l.elapsed() >= AWAY) && (!on_air || shared.state.lock().unwrap().settings.send_presence) { super::used(&mut focus, true).await; }
        tokio::time::sleep(Duration::from_secs(5)).await;
        let (focused, on) = { let s = shared.state.lock().unwrap(); (s.focused, s.settings.send_presence) };
        if focused { looked = Some(Instant::now()); }
        let here = on && looked.is_some_and(|l| l.elapsed() < AWAY);
        if !here && !(on_air && !on) || here && told.is_some_and(|t| t.elapsed() < SIGN) { continue; }
        // The status message would be lost without saying it again.
        let kept = shared.state.lock().unwrap().presence.get(&me).map(|p| p.said.clone());
        let said = match kept { Some(said) => said, None => match ask(client.clone(), me.clone()).await { Some(found) => found.map(|p| p.said).unwrap_or_default(), None => { tokio::time::sleep(LATER).await; continue; } } };
        let sent = client.set_presence(if here { PresenceState::Online } else { PresenceState::Offline }, (!said.is_empty()).then_some(said), true).await;
        if let Err(e) = sent { tracing::info!("the server doesn't take presence: {e}"); tokio::time::sleep(LATER).await; continue; }
        if here && told.is_none() && ask(client.clone(), me.clone()).await.is_some_and(|p| p.is_none()) { tracing::info!("the server keeps no presence"); return; }
        told = here.then(Instant::now);
        on_air = here;
    }
}

/// Keeps track of who was verified, by comparing pictures or scanning a code.
pub async fn verified(client: Client, shared: Shared) {
    let mut people = shared.people.subscribe();
    let news = loop { match client.encryption().user_identities_stream().await { Ok(news) => break news, Err(_) => tokio::time::sleep(Duration::from_secs(5)).await } };
    let mut news = Box::pin(news);
    let me = client.user_id().map(ToString::to_string).unwrap_or_default();
    let mut known: HashSet<String> = HashSet::new();
    loop {
        people.borrow_and_update();
        let look: Vec<String> = { let s = shared.state.lock().unwrap(); s.rooms.iter().filter_map(|r| r.partner.as_ref()).chain(s.members.iter().map(|m| &m.user_id)).filter(|u| **u != me && !known.contains(*u)).cloned().collect() };
        let mut found = Vec::new();
        for user in look {
            let Ok(id) = UserId::parse(&user) else { continue };
            // Only looks at what is stored here.
            let good = client.encryption().get_user_identity(&id).await.ok().flatten().is_some_and(|i| i.is_verified());
            known.insert(user.clone());
            found.push((user, good));
        }
        shared.change(|s| { let mut new = false; for (user, good) in found { new |= if good { s.trusted.insert(user) } else { s.trusted.remove(&user) }; } new });
        tokio::select! {
            update = news.next() => {
                let Some(update) = update else { return };
                let changed: Vec<String> = update.new.keys().chain(update.changed.keys()).map(ToString::to_string).collect();
                // Everybody was verified with the own identity.
                if changed.contains(&me) { known.clear(); } else { for user in changed { known.remove(&user); } }
            }
            _ = people.changed() => {}
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
