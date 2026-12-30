//! The unread threads of all rooms.
use super::{Room, RoomState, Shared, event_text, rooms};
use crate::model::FreshThread;
use matrix_sdk::{Client, event_cache::EventCache, ruma::{EventId, OwnedEventId, OwnedRoomId, events::receipt::{ReceiptThread, ReceiptType}}};
use std::{collections::{BTreeMap, HashMap, HashSet}, time::Duration};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

/// The threads of a room that are known, and whether the user wrote in them.
type Known = BTreeMap<OwnedEventId, bool>;

/// Keeps [`crate::model::State::fresh_threads`] up to date. Only looks into rooms where something happened.
pub async fn watch(client: Client, shared: Shared) {
    let cache = loop { if let Some(cache) = client.event_cache() { break cache.clone(); } tokio::time::sleep(Duration::from_millis(500)).await; };
    let mut news = cache.subscribe_to_room_generic_updates();
    let mut known: HashMap<OwnedRoomId, Known> = HashMap::new();
    let all = || client.joined_rooms().into_iter().map(|r| r.room_id().to_owned()).collect::<HashSet<_>>();
    let mut due = all();
    loop {
        for id in due.drain() {
            let found = match client.get_room(&id).filter(|r| r.state() == RoomState::Joined && !r.is_space()) {
                Some(room) => look(&room, &cache, known.entry(id.clone()).or_default()).await.unwrap_or_else(|e| { tracing::info!("no threads of a room: {e:#}"); Vec::new() }),
                None => { known.remove(&id); Vec::new() }
            };
            shared.change(|s| {
                if s.fresh_threads.iter().filter(|t| t.room == id.as_str()).eq(found.iter()) { return false; }
                s.fresh_threads.retain(|t| t.room != id.as_str());
                s.fresh_threads.extend(found);
                true
            });
        }
        match news.recv().await {
            Ok(update) => { due.insert(update.room_id); }
            // Too many to know which ones.
            Err(RecvError::Lagged(_)) => due = all(),
            Err(RecvError::Closed) => return,
        }
        // They come in bursts.
        tokio::time::sleep(Duration::from_millis(500)).await;
        loop { match news.try_recv() {
            Ok(update) => { due.insert(update.room_id); }
            Err(TryRecvError::Lagged(_)) => due = all(),
            Err(_) => break,
        } }
    }
}

/// The thread an event belongs to. Most events are in none, and those aren't even read.
fn root(event: &str) -> Option<(OwnedEventId, serde_json::Value)> {
    if !event.contains("m.thread") { return None; }
    let event: serde_json::Value = serde_json::from_str(event).ok()?;
    let relation = &event["content"]["m.relates_to"];
    if relation["rel_type"] != "m.thread" { return None; }
    Some((EventId::parse(relation["event_id"].as_str()?).ok()?, event))
}

async fn look(room: &Room, cache: &EventCache, known: &mut Known) -> anyhow::Result<Vec<FreshThread>> {
    let me = room.own_user_id();
    let (events, _guard) = cache.room(room.room_id()).await?;
    for event in events.events().await? {
        if let Some((root, event)) = root(event.raw().json().get()) { *known.entry(root).or_default() |= event["sender"] == me.as_str(); }
    }
    let mut out = Vec::new();
    let mut read_until = None;
    for (id, took_part) in known.iter() {
        let Some(info) = cache.thread_info(room.room_id(), id).await? else { continue };
        if info.read_receipts.num_unread == 0 { continue; }
        let last = match &info.latest_event { Some(last) => events.find_event(last).await?.and_then(|e| e.timestamp()), None => None }.map_or(0, |ts| u64::from(ts.0));
        // Some apps tell that the whole room was read, threads included.
        if read_until.is_none() {
            let mut until = 0;
            for kind in [ReceiptType::Read, ReceiptType::ReadPrivate] {
                if let Some((_, receipt)) = room.load_user_receipt(kind, &ReceiptThread::Unthreaded, me).await? { until = until.max(receipt.ts.map_or(0, |ts| u64::from(ts.0))); }
            }
            read_until = Some(until);
        }
        if last > 0 && read_until.is_some_and(|until| until >= last) { continue; }
        // The first message may be older than what is kept here.
        let first = match room.load_or_fetch_event(id, None).await { Ok(event) => serde_json::from_str(event.raw().json().get()).unwrap_or_default(), Err(e) => { tracing::info!("the start of a thread is missing: {e}"); serde_json::Value::Null } };
        let sender = first["sender"].as_str().unwrap_or_default();
        out.push(FreshThread {
            room: room.room_id().to_string(), root: id.to_string(),
            sender: if sender.is_empty() { String::new() } else { rooms::name(room, sender).await }, text: if first.is_null() { String::new() } else { event_text(&first) },
            time_ms: last, count: info.read_receipts.num_notifications, mentions: info.read_receipts.num_mentions,
            mine: *took_part || sender == me.as_str() || info.read_receipts.num_mentions > 0 || first["unsigned"]["m.relations"]["m.thread"]["current_user_participated"] == true,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_replies_in_threads_name_one() {
        let of = |json: &str| super::root(json).map(|r| r.0.to_string());
        assert_eq!(of(r#"{"content":{"m.relates_to":{"rel_type":"m.thread","event_id":"$a"}}}"#).as_deref(), Some("$a"));
        // The first message only mentions that there is a thread.
        assert_eq!(of(r#"{"content":{"body":"x"},"unsigned":{"m.relations":{"m.thread":{"count":2}}}}"#), None);
        assert_eq!(of(r#"{"content":{"m.relates_to":{"rel_type":"m.replace","event_id":"$a"}}}"#), None);
        assert_eq!(of("m.thread"), None);
    }
}
