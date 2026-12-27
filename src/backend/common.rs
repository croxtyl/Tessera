//! Choices that are kept in the account, in the places where Element keeps them, so both follow each other.
use super::{Shared, Task, lists};
use crate::model::{Common, Previews, Section, Sections};
use anyhow::{Context, Result, bail};
use matrix_sdk::{
    Client, Room,
    ruma::{RoomId, events::{AnyGlobalAccountDataEvent, AnyRoomAccountDataEvent, tag::{TagInfo, TagName}}, serde::Raw},
};
use serde_json::{Value, json};

pub(super) const ELEMENT: &str = "im.vector.web.settings";
const PREVIEWS: &str = "io.element.msc4278.media_preview_config";
/// Two proposals for the same thing: lists of who may invite, and one switch for all.
const INVITES: &str = "org.matrix.msc4155.invite_permission_config";
const INVITES_SIMPLE: &str = "m.invite_permission_config";
const PREFIX: &str = "element.io.section.";

#[derive(Clone, Debug)]
pub enum Action {
    AddSection { name: String, room: Option<String> },
    RenameSection { tag: String, name: String },
    RemoveSection(String),
    /// Up or down by one.
    MoveSection { tag: String, down: bool },
    PutInSection { room: String, tag: Option<String> },
    ShowSections(bool),
    ShowPeople(bool),
    BlockInvites(bool),
    Previews(Previews),
    InvitePictures(bool),
    Lists(lists::Action),
    Tell { zone: bool },
}

async fn read(client: &Client, kind: &str) -> Result<Value> {
    Ok(match client.account().account_data_raw(kind.into()).await? { Some(raw) => serde_json::from_str(raw.json().get())?, None => Value::Null })
}

/// The latest content from the server, as the copy here may be behind and would undo something.
pub(super) async fn change(client: &Client, kind: &str, with: impl FnOnce(&mut Value)) -> Result<()> {
    let mut content = match client.account().fetch_account_data(kind.into()).await? { Some(raw) => serde_json::from_str(raw.json().get())?, None => json!({}) };
    if !content.is_object() { content = json!({}); }
    with(&mut content);
    client.account().set_account_data_raw(kind.into(), Raw::new(&content)?.cast_unchecked()).await?;
    Ok(())
}

pub(super) async fn settings(client: &Client) -> Result<Value> { read(client, ELEMENT).await }

/// What others wrote there may be anything.
fn sections(settings: &Value) -> Sections {
    let known: Vec<Section> = settings["RoomList.CustomSectionData"].as_object().into_iter().flatten().filter_map(|(tag, s)| {
        (tag.starts_with(PREFIX) && s["tag"] == **tag).then(|| Some(Section { tag: tag.clone(), name: s["name"].as_str()?.to_owned() }))?
    }).collect();
    let mut order: Vec<String> = Vec::new();
    for tag in settings["RoomList.OrderedCustomSections"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if (tag == Sections::CHATS || tag == Sections::PEOPLE || known.iter().any(|s| s.tag == tag)) && !order.iter().any(|o| o == tag) { order.push(tag.into()); }
    }
    if !order.iter().any(|t| t == Sections::PEOPLE) { order.insert(0, Sections::PEOPLE.into()); }
    // One that lost its place still has rooms in it.
    for s in &known { if !order.contains(&s.tag) { order.push(s.tag.clone()); } }
    if !order.iter().any(|t| t == Sections::CHATS) { order.push(Sections::CHATS.into()); }
    Sections { shown: settings["RoomList.showSections"].as_bool().unwrap_or(true), people: settings["RoomList.showPeopleSection"].as_bool().unwrap_or(true), known, order }
}

async fn load(client: &Client) -> Result<Common> {
    let (settings, previews) = (read(client, ELEMENT).await?, read(client, PREVIEWS).await?);
    let blocked = read(client, INVITES).await?["blocked_users"].as_array().is_some_and(|l| l.iter().any(|u| u == "*")) || read(client, INVITES_SIMPLE).await?["default_action"] == "block";
    let (lists, own_list, banned) = lists::load(client, &settings).await;
    Ok(Common {
        lists, own_list, banned,
        sections: sections(&settings), invites_blocked: blocked,
        previews: match previews["media_previews"].as_str() { Some("off") => Previews::Off, Some("private") => Previews::Private, _ => Previews::On },
        invite_pictures: previews["invite_avatars"] != "off",
        ..Common::default()
    })
}

fn section_of(tags: impl Iterator<Item = String>) -> Option<String> { tags.filter(|t| t.starts_with(PREFIX)).min() }

/// Which ways of blocking invitations the server knows.
async fn blocking(client: &Client) -> Result<(bool, bool)> {
    let all = client.unstable_features().await?;
    let has = |name: &str| all.iter().any(|f| f.as_str() == name);
    Ok((has("org.matrix.msc4155"), has("org.matrix.msc4380.stable")))
}

pub(super) async fn refresh(client: &Client, shared: &Shared) {
    match load(client).await {
        Ok(found) => shared.update(|s| s.common = Common { can_block: s.common.can_block, ..found }),
        Err(e) => tracing::warn!("couldn't read the account's choices: {e:#}"),
    }
}

pub(super) fn watch(client: &Client, shared: &Shared) -> Task {
    client.add_event_handler({ let shared = shared.clone(); move |event: Raw<AnyGlobalAccountDataEvent>, client: Client| {
        let shared = shared.clone();
        async move { if matches!(event.get_field::<String>("type"), Ok(Some(kind)) if [ELEMENT, PREVIEWS, INVITES, INVITES_SIMPLE].contains(&kind.as_str())) { refresh(&client, &shared).await; } }
    } });
    client.add_event_handler({ let shared = shared.clone(); move |event: Raw<matrix_sdk::ruma::events::AnySyncStateEvent>, room: Room, client: Client| {
        let shared = shared.clone();
        async move {
            if !matches!(event.get_field::<String>("type"), Ok(Some(kind)) if lists::is_rule(&kind)) { return; }
            let followed = shared.state.lock().unwrap().common.lists.iter().any(|l| l.0 == room.room_id().as_str());
            if followed { refresh(&client, &shared).await; }
        }
    } });
    client.add_event_handler({ let shared = shared.clone(); move |event: Raw<AnyRoomAccountDataEvent>, room: Room| {
        let shared = shared.clone();
        async move {
            if !matches!(event.get_field::<String>("type"), Ok(Some(kind)) if kind == "m.tag") { return; }
            let Ok(event) = serde_json::from_str::<Value>(event.json().get()) else { return };
            let tag = section_of(event["content"]["tags"].as_object().into_iter().flatten().map(|(t, _)| t.clone()));
            shared.update(|s| match tag { Some(tag) => { s.tags.insert(room.room_id().to_string(), tag); } None => { s.tags.remove(room.room_id().as_str()); } });
        }
    } });
    let (client, shared) = (client.clone(), shared.clone());
    Task(tokio::spawn(async move {
        refresh(&client, &shared).await;
        for room in client.joined_rooms() {
            let Ok(Some(tags)) = room.tags().await else { continue };
            if let Some(tag) = section_of(tags.keys().map(ToString::to_string)) { shared.update(|s| { s.tags.entry(room.room_id().to_string()).or_insert(tag); }); }
        }
        if let Ok((lists, simple)) = blocking(&client).await { shared.update(|s| s.common.can_block = lists || simple); }
    }))
}

/// A room is in one section at most, and that includes the favourites.
async fn put(client: &Client, room: &str, tag: Option<&str>) -> Result<()> {
    let room = client.get_room(&RoomId::parse(room)?).context("that room is gone")?;
    let old: Vec<TagName> = room.tags().await?.into_iter().flat_map(|t| t.into_keys()).filter(|t| Some(t.as_ref()) != tag && (t.as_ref().starts_with(PREFIX) || (tag.is_some() && matches!(t, TagName::Favorite | TagName::LowPriority)))).collect();
    if let Some(tag) = tag { room.set_tag(tag.into(), TagInfo::new()).await?; }
    for tag in old { room.remove_tag(tag).await?; }
    Ok(())
}

pub(super) async fn act(client: &Client, shared: &Shared, action: Action) -> Result<()> {
    match action {
        Action::Lists(action) => lists::act(client, shared, action).await?,
        Action::Tell { zone } => tell_zone(client, zone.then(|| zone_now(shared)).flatten()).await?,
        Action::AddSection { name, room } => {
            let id = format!("{PREFIX}{}", uuid());
            let (tag, name) = (id.clone(), name.trim().to_owned());
            if name.is_empty() { bail!("a section needs a name"); }
            change(client, ELEMENT, |all| {
                let mut order = sections(all).order;
                order.insert(order.iter().position(|t| t == Sections::CHATS).unwrap_or(order.len()), tag.clone());
                if !all["RoomList.CustomSectionData"].is_object() { all["RoomList.CustomSectionData"] = json!({}); }
                all["RoomList.CustomSectionData"][&tag] = json!({ "tag": tag, "name": name, "spaceId": "home-space" });
                all["RoomList.OrderedCustomSections"] = json!(order);
            }).await?;
            if let Some(room) = room { put(client, &room, Some(&id)).await?; }
        }
        Action::RenameSection { tag, name } => change(client, ELEMENT, |all| if let Some(s) = all["RoomList.CustomSectionData"].get_mut(&tag) { s["name"] = json!(name.trim()); }).await?,
        Action::RemoveSection(tag) => {
            for room in client.joined_rooms() { if room.tags().await?.is_some_and(|t| t.keys().any(|k| k.as_ref() == tag)) { room.remove_tag(tag.as_str().into()).await?; } }
            change(client, ELEMENT, |all| {
                if let Some(known) = all["RoomList.CustomSectionData"].as_object_mut() { known.remove(&tag); }
                all["RoomList.OrderedCustomSections"] = json!(sections(all).order);
            }).await?;
        }
        Action::MoveSection { tag, down } => change(client, ELEMENT, |all| {
            let mut order = sections(all).order;
            if let Some(at) = order.iter().position(|t| *t == tag) { let to = if down { at + 1 } else { at.wrapping_sub(1) }; if to < order.len() { order.swap(at, to); } }
            all["RoomList.OrderedCustomSections"] = json!(order);
        }).await?,
        Action::PutInSection { room, tag } => put(client, &room, tag.as_deref()).await?,
        Action::ShowSections(on) => change(client, ELEMENT, |all| all["RoomList.showSections"] = json!(on)).await?,
        Action::ShowPeople(on) => change(client, ELEMENT, |all| all["RoomList.showPeopleSection"] = json!(on)).await?,
        Action::BlockInvites(on) => {
            let (lists, simple) = blocking(client).await?;
            if !lists && !simple { bail!("your server can't block invitations"); }
            if lists { change(client, INVITES, |all| {
                let mut users: Vec<Value> = all["blocked_users"].as_array().cloned().unwrap_or_default();
                users.retain(|u| u != "*");
                if on { users.push(json!("*")); }
                all["blocked_users"] = json!(users);
            }).await?; }
            if simple { change(client, INVITES_SIMPLE, |all| all["default_action"] = json!(if on { "block" } else { "allow" })).await?; }
        }
        Action::Previews(which) => change(client, PREVIEWS, |all| all["media_previews"] = json!(match which { Previews::On => "on", Previews::Private => "private", Previews::Off => "off" })).await?,
        Action::InvitePictures(on) => change(client, PREVIEWS, |all| all["invite_avatars"] = json!(if on { "on" } else { "off" })).await?,
    }
    Ok(())
}

/// Where the user is in time, in their profile, so that others know when it's night there.
const ZONES: [&str; 2] = ["m.tz", "us.cloke.msc4175.tz"];

fn zone_now(shared: &Shared) -> Option<String> {
    let chosen = shared.state.lock().unwrap().settings.view.zone.clone();
    if chosen.is_empty() { iana_time_zone::get_timezone().ok() } else { Some(chosen) }
}

pub(super) async fn tell_zone(client: &Client, zone: Option<String>) -> Result<()> {
    use matrix_sdk::ruma::api::client::profile::{ProfileFieldName, ProfileFieldValue};
    let stable = client.unstable_features().await?.iter().any(|f| f.as_str() == "us.cloke.msc4175.stable") || client.supported_versions().await?.versions.iter().any(|v| *v >= matrix_sdk::ruma::api::MatrixVersion::V1_16);
    let name = ZONES[usize::from(!stable)];
    match zone {
        Some(zone) => client.account().set_profile_field(ProfileFieldValue::new(name, json!(zone))?).await?,
        None => client.account().delete_profile_field(ProfileFieldName::from(name)).await?,
    }
    Ok(())
}

/// The time zone someone tells, if there is one of that name.
pub(super) async fn zone_of(client: &Client, user: &matrix_sdk::ruma::UserId) -> Option<String> {
    let profile = client.account().fetch_user_profile_of(user).await.ok()?;
    ZONES.iter().find_map(|name| profile.get(name)?.as_str().filter(|z| z.parse::<chrono_tz::Tz>().is_ok()).map(str::to_owned))
}

/// Random, in the form others expect.
fn uuid() -> String {
    let n = (rand::random::<u128>() & !(0xf000 << 64) & !(0xc << 60)) | (0x4000 << 64) | (0x8 << 60);
    let hex = format!("{n:032x}");
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_survive_nonsense() {
        assert_eq!(sections(&Value::Null).order, [Sections::PEOPLE, Sections::CHATS]);
        let (a, b) = (format!("{PREFIX}a"), format!("{PREFIX}b"));
        let found = sections(&json!({ "RoomList.CustomSectionData": { &a: { "tag": a, "name": "Work" }, &b: { "tag": b, "name": "Home" }, "m.bad": { "tag": "m.bad", "name": "x" }, format!("{PREFIX}c"): 5 }, "RoomList.OrderedCustomSections": [b, "chats", "gone", 7, b] }));
        assert_eq!(found.order, [Sections::PEOPLE, &b, Sections::CHATS, &a]);
        assert_eq!(found.known.len(), 2);
        assert!(found.shown && found.people);
    }

    #[test]
    fn ids_have_the_usual_form() {
        let id = uuid();
        assert_eq!((id.len(), &id[14..15], &id[19..20] >= "8" && &id[19..20] <= "b"), (36, "4", true));
    }
}
