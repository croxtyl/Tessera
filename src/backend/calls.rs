//! How the calls of a room went: when they began, how long people talked, and whether anybody answered.
//!
//! Rooms only keep who joined and left when. Everything else is worked out from that, for as much of the
//! history as is loaded.
use super::Shared;
use crate::{call::signal::{self, DECLINE_EVENT, Format, MEMBER_EVENT, NOTIFY_EVENT, STICKY_DRAFT, STICKY_EVENT, STICKY_MS}, model::{Outcome, PastCall, now_ms}};
use eyeball_im::VectorDiff;
use futures_util::FutureExt;
use matrix_sdk::{Room, deserialized_responses::TimelineEvent, event_cache::RoomEventCacheUpdate};
use serde_json::Value;
use std::{collections::{BTreeMap, BTreeSet}, time::Duration};

/// An announcement may reach the server a little before or after the membership it is about.
const SLACK_MS: u64 = 30_000;

fn counts(kind: &str) -> bool { kind.starts_with("m.call.") || [MEMBER_EVENT, STICKY_EVENT, STICKY_DRAFT, NOTIFY_EVENT, "m.rtc.notification", DECLINE_EVENT, "m.rtc.decline"].contains(&kind) }

/// Follows the loaded part of a room.
pub async fn watch(room: Room, shared: Shared) {
    let place = room.room_id().to_string();
    let me = room.own_user_id().to_string();
    // Not there until the first sync has begun.
    let cache = loop { 
        if let Some(all) = room.client().event_cache() && let Ok(found) = all.room(room.room_id()).await { break found; }
        tokio::time::sleep(Duration::from_secs(1)).await;
    };
    let Ok((first, mut news)) = cache.0.subscribe().await else { return };
    let mut known: BTreeMap<String, Value> = BTreeMap::new();
    let mut take = |events: Vec<TimelineEvent>| {
        let mut new = false;
        for event in events {
            let raw = event.raw();
            if !raw.get_field::<String>("type").ok().flatten().is_some_and(|k| counts(&k)) { continue; }
            let Ok(json) = raw.deserialize_as_unchecked::<Value>() else { continue };
            let Some(id) = json["event_id"].as_str().map(str::to_owned) else { continue };
            new |= known.insert(id, json).is_none();
        }
        new.then(|| history(known.values(), &me, now_ms()))
    };
    let mut next = Some(first);
    loop {
        if let Some(calls) = next.take().and_then(&mut take) {
            shared.change(|s| { let new = s.timeline.room == place && s.calls != calls; if new { s.calls = calls; } new });
        }
        // What comes in one go is looked at together.
        let mut events = Vec::new();
        let mut update = Some(news.recv().await);
        while let Some(one) = update {
            use tokio::sync::broadcast::error::RecvError;
            match one {
                Ok(RoomEventCacheUpdate::UpdateTimelineEvents(changes)) => for diff in changes.diffs { match diff {
                    VectorDiff::Append { values } | VectorDiff::Reset { values } => events.extend(values),
                    VectorDiff::PushFront { value } | VectorDiff::PushBack { value } | VectorDiff::Insert { value, .. } | VectorDiff::Set { value, .. } => events.push(value),
                    _ => {}
                } },
                Ok(_) => {}
                Err(RecvError::Lagged(_)) => events.extend(cache.0.events().await.unwrap_or_default()),
                Err(RecvError::Closed) => return,
            }
            update = news.recv().now_or_never();
        }
        next = Some(events);
    }
}

/// Someone was in a call from one device.
#[derive(Clone, Debug)]
struct Stay { user: String, from: u64, /** Unknown while it goes on. */ to: Option<u64>, /** They never said goodbye, so when they left is a guess. */ guess: bool }

/// Everybody's stays, from their announcements in any order.
fn stays<'a>(events: impl Iterator<Item = &'a Value>, now: u64) -> Vec<Stay> {
    struct Seen<'a> { at: u64, user: &'a str, key: (bool, String), /** Since when, and how long this is good for. */ joined: Option<(u64, u64)> }
    let mut seen: Vec<Seen> = events.filter_map(|e| {
        let (kind, user, at, content) = (e["type"].as_str()?, e["sender"].as_str()?, e["origin_server_ts"].as_u64()?, &e["content"]);
        let (key, joined) = match kind {
            MEMBER_EVENT | "m.call.member" => {
                let good = content["expires"].as_u64().unwrap_or(signal::EXPIRY_MS);
                ((false, e["state_key"].as_str()?.to_owned()), signal::parse_member(user, content, at, at).map(|m| (m.created_ts.min(at), m.created_ts.min(at).saturating_add(good))))
            }
            STICKY_EVENT | STICKY_DRAFT => {
                let format = if kind == STICKY_EVENT { Format::Sticky } else { Format::Draft };
                let key = content["msc4354_sticky_key"].as_str().or_else(|| content["member"]["id"].as_str())?;
                ((true, format!("{user} {key}")), signal::parse_sticky(format, user, None, content, at).map(|_| (at, at + STICKY_MS)))
            }
            _ => return None,
        };
        Some(Seen { at, user, key, joined })
    }).collect();
    seen.sort_by_key(|s| s.at);
    let (mut done, mut open) = (Vec::new(), BTreeMap::<(bool, String), (Stay, u64)>::new());
    for s in seen {
        let before = open.remove(&s.key);
        match (before, s.joined) {
            (Some((stay, until)), Some((_, new))) if until >= s.at => { open.insert(s.key, (stay, new)); }
            (before, joined) => {
                if let Some((stay, until)) = before { done.push(Stay { to: Some(until.min(s.at)), guess: until < s.at, ..stay }); }
                if let Some((from, until)) = joined { open.insert(s.key, (Stay { user: s.user.to_owned(), from, to: None, guess: false }, until)); }
            }
        }
    }
    done.extend(open.into_values().map(|(stay, until)| if until <= now { Stay { to: Some(until), guess: true, ..stay } } else { stay }));
    done.sort_by_key(|s| s.from);
    done
}

/// The calls of a room, by the event that announced them.
pub fn history<'a>(events: impl Iterator<Item = &'a Value> + Clone, me: &str, now: u64) -> BTreeMap<String, PastCall> {
    let mut found = BTreeMap::new();
    let of = |kinds: &'static [&'static str]| events.clone().filter(move |e| e["type"].as_str().is_some_and(|k| kinds.contains(&k)));

    // Stays that touch each other are one call.
    let mut calls: Vec<Vec<Stay>> = Vec::new();
    let mut end = 0;
    for stay in stays(events.clone(), now) {
        let to = stay.to.unwrap_or(u64::MAX);
        if stay.from > end || calls.is_empty() { calls.push(Vec::new()); end = 0; }
        end = end.max(to);
        if let Some(call) = calls.last_mut() { call.push(stay); }
    }
    for event in of(&[NOTIFY_EVENT, "m.rtc.notification"]) {
        let (Some(id), Some(at)) = (event["event_id"].as_str(), event["origin_server_ts"].as_u64()) else { continue };
        let refused = of(&[DECLINE_EVENT, "m.rtc.decline"]).find(|d| d["content"]["m.relates_to"]["event_id"] == id).and_then(|d| d["sender"].as_str());
        let mut call = PastCall { video: event["content"]["m.call.intent"] == "video", since_ms: at, ..PastCall::default() };
        // The one that was going on then, or else the nearest: another may have begun right after it.
        let away = |c: &[Stay]| { let (from, to) = (c.iter().map(|s| s.from).min()?, c.iter().map(|s| s.to.unwrap_or(u64::MAX)).max()?); Some(from.saturating_sub(at).max(at.saturating_sub(to))).filter(|a| *a <= SLACK_MS) };
        let stays = calls.iter().filter_map(|c| Some((away(c)?, c))).min_by_key(|c| c.0).map(|c| c.1);
        if let Some(stays) = stays {
            call.people = stays.iter().map(|s| s.user.clone()).collect::<BTreeSet<_>>().into_iter().collect();
            let several = |at: u64| stays.iter().filter(|s| s.from <= at && s.to.is_none_or(|to| at < to)).map(|s| &s.user).collect::<BTreeSet<_>>().len() > 1;
            let talk = stays.iter().map(|s| s.from).find(|from| several(*from));
            let running = stays.iter().any(|s| s.to.is_none());
            call.since_ms = talk.unwrap_or(stays[0].from);
            call.outcome = match (talk, running, refused) {
                (_, true, None) | (Some(_), true, _) => Outcome::Running,
                (Some(_), false, _) => Outcome::Over,
                (None, _, Some(user)) => Outcome::Declined(user.into()),
                (None, false, None) => Outcome::Unanswered,
            };
            // Over once the second to last one has gone.
            let last = stays.iter().filter(|s| s.to.is_some_and(|to| to > 0 && several(to - 1))).max_by_key(|s| s.to);
            if call.outcome == Outcome::Over && let (Some(from), Some(last)) = (talk, last) && !last.guess { call.length_ms = last.to.unwrap_or(from).saturating_sub(from); }
        } else if let Some(user) = refused { call.outcome = Outcome::Declined(user.into()); }
        found.insert(id.to_owned(), call);
    }

    // Between two people, without a call server.
    for invite in of(&["m.call.invite"]) {
        let (Some(id), Some(at), Some(caller)) = (invite["event_id"].as_str(), invite["origin_server_ts"].as_u64(), invite["sender"].as_str()) else { continue };
        let name = &invite["content"]["call_id"];
        let first = |kind: &'static str| of(&["m.call.answer", "m.call.reject", "m.call.hangup", "m.call.select_answer"]).filter(|e| e["type"] == kind && e["content"]["call_id"] == *name)
            .filter_map(|e| Some((e["origin_server_ts"].as_u64()?, e["sender"].as_str()?))).min();
        let (answer, over) = (first("m.call.answer").filter(|a| a.1 != caller), first("m.call.hangup"));
        let mut call = PastCall { direct: true, video: invite["content"]["offer"]["sdp"].as_str().is_some_and(|s| s.contains("m=video")), since_ms: answer.map_or(at, |a| a.0), people: vec![caller.to_owned()], ..PastCall::default() };
        if let Some((_, other)) = answer { call.people.push(other.into()); }
        call.outcome = match (answer, over, first("m.call.reject")) {
            (Some(answer), Some(over), _) => { call.length_ms = over.0.saturating_sub(answer.0); Outcome::Over }
            (Some(_), None, _) => Outcome::Running,
            (None, _, Some(by)) => Outcome::Declined(by.1.into()),
            (None, Some(_), None) => Outcome::Unanswered,
            (None, None, None) if at + invite["content"]["lifetime"].as_u64().unwrap_or(60_000).min(120_000) < now => Outcome::Unanswered,
            _ => Outcome::Unknown,
        };
        found.insert(id.to_owned(), call);
    }
    for call in found.values_mut() { call.missed = call.outcome == Outcome::Unanswered && !call.people.iter().any(|u| u == me); }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MINUTE: u64 = 60_000;
    fn event(id: &str, kind: &str, sender: &str, minute: u64, content: Value) -> Value { json!({ "event_id": id, "type": kind, "sender": sender, "state_key": format!("_{sender}_DEV_m.call"), "origin_server_ts": minute * MINUTE, "content": content }) }
    fn join(sender: &str, minute: u64) -> Value { event(&format!("${sender}{minute}"), MEMBER_EVENT, sender, minute, signal::membership("DEV", "id", &("https://sfu.test".into(), None), "!r:x", signal::EXPIRY_MS, None, true)) }
    fn leave(sender: &str, minute: u64) -> Value { event(&format!("${sender}{minute}"), MEMBER_EVENT, sender, minute, json!({})) }
    fn ring(id: &str, sender: &str, minute: u64) -> Value { event(id, NOTIFY_EVENT, sender, minute, signal::ring("$m", true, true, minute * MINUTE)) }
    fn of(events: &[Value], id: &str) -> PastCall { history(events.iter(), "@me:x", 100 * MINUTE)[id].clone() }

    #[test]
    fn talking_counts_from_the_second_to_the_second_to_last() {
        let mut events = vec![join("@a:x", 1), ring("$one", "@a:x", 1), join("@me:x", 3), leave("@a:x", 8), leave("@me:x", 9), join("@a:x", 20), ring("$two", "@a:x", 20), leave("@a:x", 21)];
        for _ in 0..2 {
            let one = of(&events, "$one");
            assert_eq!((one.outcome, one.since_ms, one.length_ms, one.video, one.people.len()), (Outcome::Over, 3 * MINUTE, 5 * MINUTE, true, 2));
            let two = of(&events, "$two");
            assert_eq!((two.outcome, two.missed), (Outcome::Unanswered, true));
            // The order in which they are loaded doesn't matter.
            events.reverse();
        }
    }

    #[test]
    fn a_call_can_go_on_be_refused_or_end_without_a_word() {
        assert_eq!(of(&[join("@me:x", 90), ring("$r", "@me:x", 90), join("@a:x", 91)], "$r").outcome, Outcome::Running);
        let no = event("$no", DECLINE_EVENT, "@a:x", 2, json!({ "m.relates_to": { "rel_type": "m.reference", "event_id": "$r" } }));
        assert_eq!(of(&[join("@me:x", 1), ring("$r", "@me:x", 1), no.clone(), leave("@me:x", 3)], "$r").outcome, Outcome::Declined("@a:x".into()));
        assert_eq!(of(&[ring("$r", "@me:x", 1), no], "$r").outcome, Outcome::Declined("@a:x".into()));
        assert_eq!(of(&[ring("$r", "@me:x", 1)], "$r").outcome, Outcome::Unknown);
        // Nobody knows how long they were really there.
        let late = history([join("@me:x", 1), ring("$r", "@me:x", 1), join("@a:x", 2)].iter(), "@me:x", 1_000 * MINUTE)["$r"].clone();
        assert_eq!((late.outcome, late.length_ms), (Outcome::Over, 0));
    }

    #[test]
    fn a_call_right_after_another_is_its_own() {
        let mut soon = [join("@me:x", 2), ring("$new", "@me:x", 2)];
        for e in &mut soon { e["origin_server_ts"] = (MINUTE + 9_000).into(); }
        let mut gone = leave("@a:x", 1);
        gone["origin_server_ts"] = (MINUTE + 5_000).into();
        let events = [&[join("@a:x", 1), ring("$old", "@a:x", 1), gone][..], &soon].concat();
        assert_eq!((of(&events, "$old").outcome, of(&events, "$new").outcome), (Outcome::Unanswered, Outcome::Running));
    }

    #[test]
    fn renewed_announcements_are_one_stay() {
        let at = ("https://sfu.test".to_owned(), None);
        let sticky = |who: &str, minute| event(&format!("${who}{minute}"), STICKY_EVENT, who, minute, signal::sticky_membership(who, "DEV", "id", "key", &at, "!r:x", false));
        let bye = |who: &str, minute| event(&format!("${who}{minute}"), STICKY_EVENT, who, minute, signal::sticky_leave("id", "key"));
        let call = of(&[sticky("@a:x", 0), ring("$r", "@a:x", 0), sticky("@me:x", 1), sticky("@a:x", 30), sticky("@me:x", 31), sticky("@a:x", 60), sticky("@me:x", 61), bye("@me:x", 71), bye("@a:x", 72)], "$r");
        assert_eq!((call.outcome, call.length_ms), (Outcome::Over, 70 * MINUTE));
    }

    #[test]
    fn direct_calls() {
        let (id, legacy) = (json!({ "call_id": "c" }), |kind: &str, who: &str, minute: u64, content: &Value| event(&format!("${kind}"), kind, who, minute, content.clone()));
        let invite = legacy("m.call.invite", "@a:x", 1, &json!({ "call_id": "c", "lifetime": 60_000, "offer": { "sdp": "m=audio" } }));
        let call = of(&[invite.clone(), legacy("m.call.answer", "@me:x", 2, &id), legacy("m.call.hangup", "@a:x", 5, &id)], "$m.call.invite");
        assert_eq!((call.outcome, call.length_ms, call.video, call.direct), (Outcome::Over, 3 * MINUTE, false, true));
        assert_eq!(of(&[invite.clone(), legacy("m.call.reject", "@me:x", 2, &id)], "$m.call.invite").outcome, Outcome::Declined("@me:x".into()));
        let missed = of(&[invite], "$m.call.invite");
        assert_eq!((missed.outcome, missed.missed), (Outcome::Unanswered, true));
    }
}
