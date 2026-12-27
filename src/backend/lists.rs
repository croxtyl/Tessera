//! Lists of people and servers that nobody wants to hear from, kept in rooms that anyone can follow.
use super::{Shared, common, rooms};
use crate::model::Banned;
use anyhow::{Context, Result, bail};
use matrix_sdk::{Client, ruma::{OwnedRoomOrAliasId, RoomId, api::client::state::get_state_events}};
use serde_json::{Value, json};

#[derive(Clone, Debug)]
pub enum Action {
    Follow(String),
    Unfollow(String),
    /// A person or a server, with `*` for anything; on the user's own list.
    Add { what: String, reason: String },
    Remove(String),
}

const ROOMS: &str = "mjolnirRooms";
const OWN: &str = "mjolnirPersonalRoom";
/// The name of the rules now and before they became part of Matrix.
const PEOPLE: [&str; 3] = ["m.policy.rule.user", "m.room.rule.user", "org.matrix.mjolnir.rule.user"];
const SERVERS: [&str; 3] = ["m.policy.rule.server", "m.room.rule.server", "org.matrix.mjolnir.rule.server"];

pub(super) fn is_rule(kind: &str) -> bool { PEOPLE.contains(&kind) || SERVERS.contains(&kind) }

fn rules(events: &[Value], list: &str) -> Vec<Banned> {
    events.iter().filter_map(|e| {
        let (kind, content) = (e["type"].as_str()?, &e["content"]);
        if !is_rule(kind) || !matches!(content["recommendation"].as_str()?, "m.ban" | "org.matrix.mjolnir.ban") { return None; }
        let what = content["entity"].as_str().filter(|w| !w.is_empty() && w.len() < 512)?;
        Some(Banned { what: what.into(), server: SERVERS.contains(&kind), reason: content["reason"].as_str().unwrap_or_default().into(), list: list.into() })
    }).collect()
}

/// Whether a name fits a pattern with `*` and `?`, in time that a hostile pattern can't stretch.
pub fn fits(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut i, mut j, mut back) = (0, 0, None);
    while j < n.len() {
        if p.get(i) == Some(&'*') { back = Some((i, j)); i += 1; }
        else if p.get(i).is_some_and(|c| *c == '?' || c.eq_ignore_ascii_case(&n[j])) { i += 1; j += 1; }
        else if let Some((star, from)) = back { back = Some((star, from + 1)); i = star + 1; j = from + 1; }
        else { return false; }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// The rooms with lists, the user's own one among them.
pub(super) async fn load(client: &Client, settings: &Value) -> (Vec<(String, String)>, Option<String>, Vec<Banned>) {
    let own = settings[OWN].as_str().map(str::to_owned);
    let (mut lists, mut found) = (Vec::new(), Vec::new());
    for id in settings[ROOMS].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let Some(room) = RoomId::parse(id).ok().and_then(|id| client.get_room(&id)) else { continue };
        lists.push((id.to_owned(), room.cached_display_name().map_or_else(|| id.to_owned(), |n| n.to_string())));
        match client.send(get_state_events::v3::Request::new(room.room_id().to_owned())).await {
            Ok(all) => found.extend(rules(&all.room_state.iter().filter_map(|e| serde_json::from_str(e.json().get()).ok()).collect::<Vec<_>>(), id)),
            Err(e) => tracing::warn!("couldn't read a list of banned people: {e}"),
        }
    }
    (lists, own, found)
}

async fn own(client: &Client) -> Result<matrix_sdk::Room> {
    use matrix_sdk::ruma::api::client::room::create_room::v3::{Request, RoomPreset};
    let settings = common::settings(client).await?;
    if let Some(room) = settings[OWN].as_str().and_then(|id| RoomId::parse(id).ok()).and_then(|id| client.get_room(&id)) { return Ok(room); }
    let mut request = Request::new();
    (request.name, request.topic, request.preset) = (Some("My ban list".into()), Some("People and servers I don't want to hear from".into()), Some(RoomPreset::PrivateChat));
    let room = client.create_room(request).await?;
    let id = room.room_id().to_string();
    common::change(client, common::ELEMENT, |all| {
        all[OWN] = json!(id);
        let mut rooms = all[ROOMS].as_array().cloned().unwrap_or_default();
        rooms.insert(0, json!(id));
        all[ROOMS] = json!(rooms);
    }).await?;
    Ok(room)
}

pub(super) async fn act(client: &Client, shared: &Shared, action: Action) -> Result<()> {
    match action {
        Action::Follow(address) => {
            let id = OwnedRoomOrAliasId::try_from(address.trim()).context("that isn't the address of a room")?;
            let room = client.join_room_by_id_or_alias(&id, &[]).await?;
            let id = room.room_id().to_string();
            common::change(client, common::ELEMENT, |all| {
                let mut rooms = all[ROOMS].as_array().cloned().unwrap_or_default();
                if !rooms.iter().any(|r| *r == *id) { rooms.push(json!(id)); }
                all[ROOMS] = json!(rooms);
            }).await?;
        }
        Action::Unfollow(id) => common::change(client, common::ELEMENT, |all| if let Some(rooms) = all[ROOMS].as_array_mut() { rooms.retain(|r| *r != *id); }).await?,
        Action::Add { what, reason } => {
            let what = what.trim().to_owned();
            let person = what.starts_with('@');
            let me = client.user_id().context("not signed in")?;
            if what.is_empty() { bail!("enter a person or a server"); }
            if fits(&what, if person { me.as_str() } else { me.server_name().as_str() }) { bail!("that would hide yourself"); }
            let content = json!({ "entity": what, "reason": reason.trim(), "recommendation": "m.ban" });
            own(client).await?.send_state_event_raw(if person { PEOPLE[0] } else { SERVERS[0] }, &format!("rule:{what}"), content).await?;
        }
        Action::Remove(what) => {
            let room = own(client).await?;
            for event in client.send(get_state_events::v3::Request::new(room.room_id().to_owned())).await?.room_state {
                let Ok(event) = serde_json::from_str::<Value>(event.json().get()) else { continue };
                if let (Some(kind), Some(key)) = (event["type"].as_str().filter(|k| is_rule(k)), event["state_key"].as_str()) && event["content"]["entity"] == *what { room.send_state_event_raw(kind, key, json!({})).await?; }
            }
        }
    }
    common::refresh(client, shared).await;
    Ok(())
}

/// Finds the polls in the recent past of a room.
pub(super) async fn polls(room: &matrix_sdk::Room, shared: &Shared) -> Result<()> {
    use matrix_sdk::room::MessagesOptions;
    let (mut from, mut found, mut ended) = (None, Vec::new(), std::collections::HashSet::new());
    let own = room.room_id().to_string();
    for _ in 0..20 {
        let mut options = MessagesOptions::backward();
        (options.from, options.limit) = (from, 100u32.into());
        let page = room.messages(options).await?;
        for event in &page.chunk {
            let Ok(event) = serde_json::from_str::<Value>(event.raw().json().get()) else { continue };
            let content = &event["content"];
            match event["type"].as_str() {
                Some("org.matrix.msc3381.poll.end" | "m.poll.end") => { ended.extend(content["m.relates_to"]["event_id"].as_str().map(str::to_owned)); }
                Some(kind @ ("org.matrix.msc3381.poll.start" | "m.poll.start")) => {
                    let start = &content[kind];
                    let question = start["question"]["org.matrix.msc1767.text"].as_str().or(start["question"]["body"].as_str()).or(start["question"]["m.text"][0]["body"].as_str());
                    if let (Some(question), Some(id)) = (question, event["event_id"].as_str()) {
                        found.push(crate::model::PastPoll { closed: ended.contains(id), event_id: id.into(), question: question.into(), time_ms: event["origin_server_ts"].as_u64().unwrap_or(0), sender: rooms::name(room, event["sender"].as_str().unwrap_or_default()).await });
                    }
                }
                _ => {}
            }
        }
        let so_far = found.clone();
        from = page.end;
        let done = from.is_none();
        shared.update(|s| s.polls = Some((own.clone(), so_far, !done)));
        if done { return Ok(()); }
    }
    shared.update(|s| if let Some(polls) = &mut s.polls { polls.2 = false; });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_fit_what_they_should() {
        for (pattern, name, fit) in [("@spam*:x", "@spammer:x", true), ("@a:x", "@a:x", true), ("@a:x", "@ab:x", false), ("*.evil.org", "a.evil.org", true), ("*.evil.org", "evil.org", false), ("?a*", "ba", true), ("*", "", true), ("", "a", false), ("EVIL.org", "evil.ORG", true)] { assert_eq!(fits(pattern, name), fit, "{pattern} {name}"); }
        let begun = std::time::Instant::now();
        assert!(!fits(&("*a".repeat(200) + "b"), &"a".repeat(500)));
        assert!(begun.elapsed().as_secs() < 2);
    }

    #[test]
    fn only_bans_are_rules() {
        let rule = |kind: &str, what: Value, advice: &str| json!({ "type": kind, "state_key": "rule:1", "content": { "entity": what, "recommendation": advice, "reason": "spam" } });
        let found = rules(&[rule(PEOPLE[2], json!("@a:x"), "org.matrix.mjolnir.ban"), rule(SERVERS[0], json!("evil.org"), "m.ban"), rule(PEOPLE[0], json!("@b:x"), "m.praise"), rule(PEOPLE[0], json!(5), "m.ban"), rule("m.room.name", json!("@c:x"), "m.ban"), json!({ "type": PEOPLE[0], "content": {} })], "!l:x");
        assert_eq!(found.iter().map(|b| (b.what.as_str(), b.server)).collect::<Vec<_>>(), [("@a:x", false), ("evil.org", true)]);
        assert!(found[0].hides("@a:x") && !found[0].hides("@b:x") && found[1].hides("@any:evil.org") && !found[1].hides("@any:good.org"));
    }
}
