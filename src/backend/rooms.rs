//! Room settings, moderation, threads, exports and developer tools.
use super::{Shared, background, event_text};
use crate::model::*;
use anyhow::{Context, Result, bail};
use matrix_sdk::{
    Client, Room, deserialized_responses::RawAnySyncOrStrippedState,
    room::{ListThreadsOptions, MessagesOptions},
    ruma::{
        EventId, MilliSecondsSinceUnixEpoch, OwnedRoomAliasId, RoomAliasId, RoomId, UserId,
        api::{Direction, client::{membership::get_member_events, threads::get_threads::v1::IncludeThreads, room::{get_event_by_timestamp, upgrade_room, Visibility}, space::get_hierarchy, state::get_state_events}},
        events::room::member::MembershipState,
    },
};
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub enum Action {
    Load,
    SetPicture(Option<PathBuf>),
    /// `invite`, `knock`, `public` or `restricted` (members of the parent space).
    SetJoin(String),
    SetHistory(String),
    SetGuests(bool),
    Publish(bool),
    AddAlias(String),
    RemoveAlias(String),
    MainAlias(Option<String>),
    /// Power needed for an action, by its Matrix name.
    Level { name: String, value: i64 },
    UserLevel { user: String, value: i64 },
    Unban(String),
    LetIn(String),
    Encrypt,
    Upgrade(String),
    BlockServer { name: String, on: bool },
    ReportRoom(String),
    ReportMessage { event_id: String, reason: String },
    /// Deletes what someone wrote recently.
    RemoveMessages(String),
    Threads,
    Polls,
    /// A picture that is on the server already.
    Face { whose: crate::slash::Face, source: String },
    /// The user's own picture, in this room only.
    OwnPicture(PathBuf),
    Export { path: PathBuf, format: Format, media: bool },
    Forget,
    AllState,
    Source(String),
    SendRaw { kind: String, state_key: Option<String>, content: String },
    PutInSpace { space: String, on: bool },
    BrowseSpace,
    SetDirect(bool),
    NewKeys,
    AddWidget { name: String, url: String },
    RemoveWidget(String),
    RoomNick(String),
    CopyLink,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format { #[default] Html, Text, Json }

const WIDGET: &str = "im.vector.modular.widgets";

pub(super) fn act(room: Room, shared: &Shared, action: Action) {
    let status = shared.clone();
    background(shared, async move { run(&room, &status, action).await });
}

/// The content of a state event, straight from the server: the local store
/// lacks some kinds, and is behind right after a change. Null if there is none.
async fn state(room: &Room, kind: &str, key: &str) -> Result<Value> {
    use matrix_sdk::ruma::api::client::state::get_state_event_for_key::v3::Request;
    match room.client().send(Request::new(room.room_id().to_owned(), kind.into(), key.into())).await {
        Ok(response) => Ok(serde_json::from_str(response.into_content().json().get())?),
        Err(e) if e.client_api_error_kind() == Some(&matrix_sdk::ruma::api::error::ErrorKind::NotFound) => Ok(Value::Null),
        Err(e) => Err(e.into()),
    }
}

/// People who aren't in the room, but banned from it or waiting to get in.
async fn outside(room: &Room, which: MembershipState) -> Result<Vec<MemberRow>> {
    let mut request = get_member_events::v3::Request::new(room.room_id().to_owned());
    request.membership = Some(which);
    Ok(room.client().send(request).await?.chunk.iter().filter_map(|e| e.deserialize_as_unchecked::<Value>().ok()).filter_map(|e| {
        let user_id = e["state_key"].as_str()?.to_owned();
        Some(MemberRow { name: e["content"]["displayname"].as_str().filter(|n| !n.is_empty()).unwrap_or(&user_id).into(), avatar: e["content"]["avatar_url"].as_str().map(Into::into), user_id, ..MemberRow::default() })
    }).collect())
}

/// Widgets can only be listed by reading the whole state, which is too much in huge rooms.
async fn widgets(room: &Room) -> Result<Vec<Widget>> {
    let events: Vec<Value> = if room.joined_members_count() <= 3000 {
        room.client().send(get_state_events::v3::Request::new(room.room_id().to_owned())).await?.room_state.iter().filter_map(|e| e.deserialize_as_unchecked::<Value>().ok()).filter(|e| e["type"] == WIDGET).collect()
    } else {
        room.get_state_events(WIDGET.into()).await?.into_iter().filter_map(|e| if let RawAnySyncOrStrippedState::Sync(raw) = e { serde_json::from_str(raw.json().get()).ok() } else { None }).collect()
    };
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    Ok(events.iter().filter_map(|e| Some(Widget { id: e["state_key"].as_str()?.into(), url: e["content"]["url"].as_str()?.into(), name: text(&e["content"]["name"]), kind: text(&e["content"]["type"]), wait_for_load: e["content"]["waitForIframeLoad"].as_bool().unwrap_or(true) })).collect())
}

async fn run(room: &Room, shared: &Shared, action: Action) -> Result<()> {
    let client = room.client();
    let done = |text: String| shared.update(|s| s.notice = Some(text));
    let mut reload = true;
    match action {
        Action::CopyLink => {
            let link = room.matrix_to_permalink().await?.to_string();
            shared.update(|s| s.copy = Some(link));
        }
        Action::Load => {}
        Action::SetPicture(Some(path)) => {
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            room.upload_avatar(&mime, tokio::fs::read(path).await?, None).await?;
        }
        Action::SetPicture(None) => { room.remove_avatar().await?; }
        Action::SetJoin(rule) => {
            let mut content = json!({ "join_rule": rule });
            if rule == "restricted" {
                let parents = parents(&client, room).await;
                if parents.is_empty() { bail!("the room has to be in a space first"); }
                content["allow"] = parents.iter().map(|id| json!({ "type": "m.room_membership", "room_id": id })).collect();
            }
            room.send_state_event_raw("m.room.join_rules", "", content).await?;
        }
        Action::SetHistory(who) => { room.send_state_event_raw("m.room.history_visibility", "", json!({ "history_visibility": who })).await?; }
        Action::SetGuests(on) => { room.send_state_event_raw("m.room.guest_access", "", json!({ "guest_access": if on { "can_join" } else { "forbidden" } })).await?; }
        Action::Publish(on) => room.privacy_settings().update_room_visibility(if on { Visibility::Public } else { Visibility::Private }).await?,
        Action::AddAlias(alias) => {
            let alias = RoomAliasId::parse(alias).context("addresses look like #name:server")?;
            if !room.privacy_settings().publish_room_alias_in_room_directory(&alias).await? { bail!("that address is taken"); }
            if room.canonical_alias().is_none() { room.privacy_settings().update_canonical_alias(Some(alias), room.alt_aliases()).await?; }
        }
        Action::RemoveAlias(alias) => {
            let alias = RoomAliasId::parse(alias)?;
            let others: Vec<OwnedRoomAliasId> = room.alt_aliases().into_iter().filter(|a| *a != alias).collect();
            let main = room.canonical_alias().filter(|a| *a != alias);
            room.privacy_settings().update_canonical_alias(main, others).await?;
            room.privacy_settings().remove_room_alias_from_room_directory(&alias).await?;
        }
        Action::MainAlias(alias) => {
            let alias = alias.map(RoomAliasId::parse).transpose()?;
            let mut others = room.alt_aliases();
            if let Some(old) = room.canonical_alias() && !others.contains(&old) { others.push(old); }
            others.retain(|a| Some(a) != alias.as_ref());
            room.privacy_settings().update_canonical_alias(alias, others).await?;
        }
        Action::Level { name, value } => {
            let mut levels = state(room, "m.room.power_levels", "").await?;
            if !levels.is_object() { levels = json!({}); }
            if matches!(name.as_str(), "ban" | "invite" | "kick" | "redact" | "events_default" | "state_default" | "users_default") { levels[&name] = value.into(); }
            else if name == "notifications.room" { if !levels["notifications"].is_object() { levels["notifications"] = json!({}); } levels["notifications"]["room"] = value.into(); }
            else { if !levels["events"].is_object() { levels["events"] = json!({}); } levels["events"][&name] = value.into(); }
            room.send_state_event_raw("m.room.power_levels", "", levels).await.context("you can't change permissions here")?;
        }
        Action::UserLevel { user, value } => {
            let user = UserId::parse(user)?;
            room.update_power_levels(vec![(&user, value.try_into()?)]).await.context("you can't change this person's role")?;
        }
        Action::Unban(user) => room.unban_user(&UserId::parse(user)?, None).await?,
        Action::LetIn(user) => room.invite_user_by_id(&UserId::parse(user)?).await?,
        Action::Encrypt => room.enable_encryption().await?,
        Action::Upgrade(version) => {
            let new = client.send(upgrade_room::v3::Request::new(room.room_id().to_owned(), version.as_str().try_into()?)).await?.replacement_room;
            let _ = client.join_room_by_id(&new).await;
            done("The room was upgraded. People are invited to follow to the new one.".into());
        }
        Action::BlockServer { name, on } => {
            let mut rules = state(room, "m.room.server_acl", "").await?;
            if !rules.is_object() { rules = json!({ "allow": ["*"], "allow_ip_literals": false }); }
            let mut deny: Vec<Value> = rules["deny"].as_array().cloned().unwrap_or_default();
            deny.retain(|d| *d != name.as_str());
            if on {
                let own = client.user_id().context("not signed in")?.server_name();
                if super::lists::fits(&name, own.as_str()) { bail!("that would lock out your own server"); }
                deny.push(name.into());
            }
            rules["deny"] = deny.into();
            room.send_state_event_raw("m.room.server_acl", "", rules).await?;
        }
        Action::ReportRoom(reason) => { room.report_room(reason).await?; done("Reported to your server's administrators".into()); reload = false; }
        Action::ReportMessage { event_id, reason } => { room.report_content(EventId::parse(event_id)?, Some(reason)).await?; done("Reported to your server's administrators".into()); reload = false; }
        Action::RemoveMessages(user) => { let count = remove_messages(room, &user).await?; done(format!("Deleted {count} recent messages from {user}")); reload = false; }
        Action::Face { whose, source } => { put_face(room, whose, source).await?; reload = false; }
        Action::OwnPicture(path) => {
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            let source = client.media().upload(&mime, tokio::fs::read(path).await?, None).await?.content_uri.to_string();
            put_face(room, crate::slash::Face::MineHere, source).await?;
            reload = false;
        }
        Action::Polls => { super::lists::polls(room, shared).await?; reload = false; }
        Action::Threads => { threads(room, shared).await?; reload = false; }
        Action::Export { path, format, media } => { let count = export(room, shared, &path, format, media).await?; done(format!("Exported {count} messages to {}", path.display())); reload = false; }
        Action::Forget => { room.forget().await?; reload = false; }
        Action::AllState => {
            let found = client.send(get_state_events::v3::Request::new(room.room_id().to_owned())).await?.room_state;
            let list: Vec<Value> = found.iter().filter_map(|e| serde_json::from_str(e.json().get()).ok()).collect();
            shared.update(|s| s.raw = Some(("Room state".into(), serde_json::to_string_pretty(&list).unwrap_or_default())));
            reload = false;
        }
        Action::Source(id) => {
            let event = room.load_or_fetch_event(&EventId::parse(&id)?, None).await?;
            let mut value: Value = serde_json::from_str(event.raw().json().get())?;
            if let Some(info) = event.encryption_info() { value["(sent by device)"] = info.sender_device.as_ref().map(ToString::to_string).into(); }
            shared.update(|s| s.raw = Some((id, serde_json::to_string_pretty(&value).unwrap_or_default())));
            reload = false;
        }
        Action::SendRaw { kind, state_key, content } => {
            let content: Value = serde_json::from_str(&content).context("the content isn't valid JSON")?;
            match state_key { Some(key) => { room.send_state_event_raw(&kind, &key, content).await?; } None => { room.send_raw(&kind, content).await?; } }
            done("Event sent".into());
        }
        Action::PutInSpace { space, on } => {
            let space = client.get_room(&RoomId::parse(space)?).context("that space isn't available")?;
            // An empty child event is how a room is taken out again.
            let content = if on { json!({ "via": room.route().await? }) } else { json!({}) };
            space.send_state_event_raw("m.space.child", room.room_id().as_str(), content).await.context("you can't change that space")?;
            if on { let _ = room.send_state_event_raw("m.space.parent", space.room_id().as_str(), json!({ "via": space.route().await?, "canonical": true })).await; }
        }
        Action::BrowseSpace => {
            let mut request = get_hierarchy::v1::Request::new(room.room_id().to_owned());
            (request.limit, request.max_depth) = (Some(100u32.into()), Some(3u32.into()));
            let found = client.send(request).await?.rooms.into_iter().map(|r| r.summary).filter(|r| r.room_id != room.room_id()).map(|r| {
                let address = r.canonical_alias.map_or_else(|| r.room_id.to_string(), |a| a.to_string());
                Listed {
                    name: r.name.unwrap_or_else(|| address.clone()), topic: r.topic.unwrap_or_default(), members: r.num_joined_members.into(), address,
                    joined: client.get_room(&r.room_id).is_some_and(|r| r.state() == matrix_sdk::RoomState::Joined), space: r.room_type.is_some(),
                }
            }).collect();
            shared.update(|s| s.space_rooms = found);
            reload = false;
        }
        Action::SetDirect(on) => room.set_is_direct(on).await?,
        Action::NewKeys => { room.discard_room_key().await?; done("New message keys will be used from the next message on".into()); reload = false; }
        Action::AddWidget { name, url } => {
            let url = url::Url::parse(&url).ok().filter(|u| u.scheme() == "https" || u.scheme() == "http").context("widgets need a web address")?;
            let id = format!("tessera_{:016x}", rand::random::<u64>());
            room.send_state_event_raw(WIDGET, &id, json!({ "id": id, "type": "m.custom", "name": name, "url": url, "creatorUserId": room.own_user_id(), "data": {} })).await?;
        }
        Action::RemoveWidget(id) => { room.send_state_event_raw(WIDGET, &id, json!({})).await?; }
        Action::RoomNick(name) => { room.set_own_member_display_name(Some(name)).await?; }
    }
    if reload { load(room, shared).await?; }
    Ok(())
}

async fn put_face(room: &Room, whose: crate::slash::Face, source: String) -> Result<()> {
    use crate::slash::Face;
    match whose {
        Face::Mine => room.client().account().set_avatar_url(Some(&matrix_sdk::ruma::OwnedMxcUri::from(source))).await?,
        Face::Room => { room.send_state_event_raw("m.room.avatar", "", json!({ "url": source })).await?; }
        Face::MineHere => {
            let me = room.own_user_id();
            let mut content = state(room, "m.room.member", me.as_str()).await?;
            anyhow::ensure!(content["membership"] == "join", "you aren't in this room");
            content["avatar_url"] = source.into();
            room.send_state_event_raw("m.room.member", me.as_str(), content).await?;
        }
    }
    Ok(())
}

/// How long the room keeps its messages, if it says so.
pub async fn keeps(room: &Room) -> Option<u64> { state(room, "m.room.retention", "").await.ok()?["max_lifetime"].as_u64().filter(|ms| *ms > 0) }

/// The other networks this room is connected to.
async fn bridges(room: &Room) -> Vec<[String; 3]> {
    let Ok(found) = room.client().send(get_state_events::v3::Request::new(room.room_id().to_owned())).await else { return Vec::new() };
    let mut all: Vec<[String; 3]> = found.room_state.iter().filter_map(|e| {
        let event: Value = serde_json::from_str(e.json().get()).ok()?;
        if !matches!(event["type"].as_str()?, "m.bridge" | "uk.half-shot.bridge") { return None; }
        let of = |v: &Value| v["displayname"].as_str().or(v["id"].as_str()).map(str::to_owned);
        let content = &event["content"];
        let network = of(&content["network"]).map(|n| format!(" ({n})")).unwrap_or_default();
        Some([format!("{}{network}", of(&content["protocol"])?), of(&content["channel"])?, content["bridgebot"].as_str().or(event["sender"].as_str())?.to_owned()])
    }).collect();
    all.sort();
    all.dedup();
    all
}

async fn parents(client: &Client, room: &Room) -> Vec<String> {
    let mut found = Vec::new();
    for space in client.joined_space_rooms() {
        if state(&space, "m.space.child", room.room_id().as_str()).await.is_ok_and(|s| s["via"].is_array()) { found.push(space.room_id().to_string()); }
    }
    found
}

pub fn row(m: &matrix_sdk::room::RoomMember) -> MemberRow {
    MemberRow {
        user_id: m.user_id().to_string(), name: m.name().to_owned(), avatar: m.avatar_url().map(|u| u.to_string()),
        power: match m.power_level() { matrix_sdk::ruma::events::room::power_levels::UserPowerLevel::Int(p) => p.into(), _ => i64::MAX },
        invited: *m.membership() == MembershipState::Invite,
    }
}

async fn load(room: &Room, shared: &Shared) -> Result<()> {
    let client = room.client();
    let (power, join, history, guests, acl, alias) = tokio::try_join!(state(room, "m.room.power_levels", ""), state(room, "m.room.join_rules", ""), state(room, "m.room.history_visibility", ""), state(room, "m.room.guest_access", ""), state(room, "m.room.server_acl", ""), state(room, "m.room.canonical_alias", ""))?;
    let (keep_ms, bridges, banned, knocking, widgets, visibility, parents) = tokio::join!(keeps(room), bridges(room), outside(room, MembershipState::Ban), outside(room, MembershipState::Knock), widgets(room), async { room.privacy_settings().get_room_visibility().await }, parents(&client, room));
    let number = |v: &Value, or: i64| v.as_i64().unwrap_or(or);
    let state_default = number(&power["state_default"], 50);
    let mut levels: std::collections::BTreeMap<String, i64> = [("ban", 50), ("invite", 0), ("kick", 50), ("redact", 50), ("events_default", 0), ("state_default", 50), ("users_default", 0)]
        .into_iter().map(|(k, or)| (k.to_owned(), number(&power[k], or))).collect();
    levels.insert("notifications.room".into(), number(&power["notifications"]["room"], 50));
    for kind in LEVELS.iter().map(|l| l.0).filter(|k| k.starts_with("m.") || k.starts_with("org.") || k.starts_with("im.")) { levels.insert(kind.into(), number(&power["events"][kind], state_default)); }
    let mine = match room.get_user_power_level(room.own_user_id()).await? { matrix_sdk::ruma::events::room::power_levels::UserPowerLevel::Int(p) => p.into(), _ => i64::MAX };
    let text = |v: &Value, or: &str| v.as_str().unwrap_or(or).to_owned();
    let list = |v: &Value| v.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect::<Vec<_>>();
    let details = Details {
        room: room.room_id().to_string(),
        version: room.version().map(|v| v.to_string()).unwrap_or_default(),
        join: text(&join["join_rule"], "invite"), history: text(&history["history_visibility"], "shared"), guests: guests["guest_access"] == "can_join",
        published: matches!(visibility, Ok(Visibility::Public)),
        main_alias: alias["alias"].as_str().map(Into::into), aliases: list(&alias["alt_aliases"]),
        banned: banned?, knocking: knocking?, widgets: widgets?, blocked_servers: list(&acl["deny"]),
        link: room.matrix_to_permalink().await.map(|l| l.to_string()).unwrap_or_default(),
        parents, levels, mine, bridges, keep_ms,
    };
    shared.update(|s| s.details = details);
    Ok(())
}

/// Permissions offered in the settings.
pub const LEVELS: [(&str, &str); 17] = [
    ("users_default", "Role of new members"),
    ("events_default", "Send messages"),
    ("m.reaction", "React to messages"),
    ("invite", "Invite people"),
    ("kick", "Remove people"),
    ("ban", "Ban people"),
    ("redact", "Delete other people's messages"),
    ("notifications.room", "Notify everyone"),
    ("m.room.name", "Change the name"),
    ("m.room.topic", "Change the topic"),
    ("m.room.avatar", "Change the picture"),
    ("m.room.pinned_events", "Pin messages"),
    ("m.room.power_levels", "Change permissions"),
    ("m.space.child", "Manage rooms in this space"),
    ("org.matrix.msc3401.call.member", "Join calls"),
    ("im.vector.modular.widgets", "Change widgets"),
    ("state_default", "Change other settings"),
];

async fn threads(room: &Room, shared: &Shared) -> Result<()> {
    let found = room.list_threads(ListThreadsOptions { include_threads: IncludeThreads::All, limit: Some(50u32.into()), ..Default::default() }).await?;
    let mut rows = Vec::new();
    for event in found.chunk {
        let Ok(json) = serde_json::from_str::<Value>(event.raw().json().get()) else { continue };
        rows.push(ThreadRow {
            root: json["event_id"].as_str().unwrap_or_default().into(), text: event_text(&json),
            sender: name(room, json["sender"].as_str().unwrap_or_default()).await, time_ms: json["origin_server_ts"].as_u64().unwrap_or(0),
            replies: json["unsigned"]["m.relations"]["m.thread"]["count"].as_u64().unwrap_or(0),
        });
    }
    shared.update(|s| s.threads = rows);
    Ok(())
}

pub async fn name(room: &Room, user: &str) -> String {
    let Ok(id) = UserId::parse(user) else { return user.into() };
    room.get_member_no_sync(&id).await.ok().flatten().map_or_else(|| user.to_owned(), |m| m.name().to_owned())
}

async fn remove_messages(room: &Room, user: &str) -> Result<usize> {
    let (mut from, mut count) = (None, 0);
    for _ in 0..10 {
        let mut options = MessagesOptions::backward();
        (options.from, options.limit) = (from, 100u32.into());
        let page = room.messages(options).await?;
        for event in &page.chunk {
            let Ok(json) = serde_json::from_str::<Value>(event.raw().json().get()) else { continue };
            // State events stay: they hold the room together.
            if json["sender"] != user || json.get("state_key").is_some() || json["type"] == "m.room.redaction" || json["unsigned"].get("redacted_because").is_some() { continue; }
            if let Some(id) = event.event_id() { room.redact(id, None, None).await?; count += 1; }
        }
        from = page.end;
        if from.is_none() { break; }
    }
    Ok(count)
}

/// Finds the message closest to a moment.
pub async fn at_date(room: &Room, ms: u64) -> Result<String> {
    let request = get_event_by_timestamp::v1::Request::new(room.room_id().to_owned(), MilliSecondsSinceUnixEpoch(ms.try_into()?), Direction::Forward);
    Ok(room.client().send(request).await.context("there's nothing after that day")?.event_id.to_string())
}

async fn export(room: &Room, shared: &Shared, path: &std::path::Path, format: Format, media: bool) -> Result<usize> {
    let (mut from, mut events) = (None, Vec::new());
    loop {
        let mut options = MessagesOptions::backward();
        (options.from, options.limit) = (from, 200u32.into());
        let page = room.messages(options).await?;
        let empty = page.chunk.is_empty();
        events.extend(page.chunk.iter().filter_map(|e| serde_json::from_str::<Value>(e.raw().json().get()).ok()));
        shared.update(|s| s.notice = Some(format!("Exporting: {} events read", events.len())));
        from = page.end;
        if from.is_none() || empty { break; }
    }
    events.reverse();
    let folder = path.with_extension("files");
    let mut names = std::collections::HashMap::new();
    let mut lines = Vec::new();
    for event in &events {
        let sender = event["sender"].as_str().unwrap_or_default().to_owned();
        if !names.contains_key(&sender) { names.insert(sender.clone(), name(room, &sender).await); }
        if event["type"] != "m.room.message" && event["type"] != "m.sticker" && event["type"] != "m.room.encrypted" && event["type"] != "org.matrix.msc3381.poll.start" { continue; }
        let content = &event["content"];
        let mut file = None;
        let source = if content["file"].is_object() { Some(json!({ "file": content["file"] })) } else { content["url"].as_str().filter(|u| u.starts_with("mxc://")).map(|u| json!({ "url": u })) };
        if media && let Some(source) = source {
            let plain = content["filename"].as_str().or(content["body"].as_str()).unwrap_or("file").rsplit(['/', '\\']).next().unwrap_or("file").trim_start_matches('.').to_owned();
            let saved = async {
                tokio::fs::create_dir_all(&folder).await?;
                let request = matrix_sdk::media::MediaRequestParameters { source: serde_json::from_value(source)?, format: matrix_sdk::media::MediaFormat::File };
                let bytes = room.client().media().get_media_content(&request, false).await?;
                let to = folder.join(format!("{}-{plain}", lines.len()));
                tokio::fs::write(&to, bytes).await?;
                Ok::<_, anyhow::Error>(to)
            }.await;
            match saved { Ok(to) => file = to.file_name().map(|n| format!("{}/{}", folder.file_name().unwrap_or_default().to_string_lossy(), n.to_string_lossy())), Err(e) => tracing::warn!("a file is missing from the export: {e:#}") }
        }
        lines.push(Line { time: event["origin_server_ts"].as_u64().unwrap_or(0), who: names[&sender].clone(), text: event_text(event), file });
    }
    let title = room.cached_display_name().map(|n| n.to_string()).unwrap_or_default();
    let out = match format { Format::Json => serde_json::to_string_pretty(&events)?, Format::Text => as_text(&title, &lines), Format::Html => as_html(&title, &lines) };
    tokio::fs::write(path, out).await?;
    Ok(if format == Format::Json { events.len() } else { lines.len() })
}

struct Line { time: u64, who: String, text: String, file: Option<String> }

fn stamp(ms: u64) -> String {
    use chrono::{Local, TimeZone};
    Local.timestamp_millis_opt(ms as i64).single().map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

fn as_text(title: &str, lines: &[Line]) -> String {
    let mut out = format!("{title}\n\n");
    for l in lines { out.push_str(&format!("[{}] {}: {}{}\n", stamp(l.time), l.who, l.text, l.file.as_ref().map(|f| format!(" ({f})")).unwrap_or_default())); }
    out
}

fn as_html(title: &str, lines: &[Line]) -> String {
    let safe = |t: &str| super::escape(t).replace('"', "&quot;");
    let mut out = format!("<!DOCTYPE html><meta charset=\"utf-8\"><title>{0}</title><style>body{{font:15px/1.5 system-ui,sans-serif;max-width:46rem;margin:2rem auto;padding:0 1rem;color:#2a2230;background:#fbf8f3}}p{{margin:.35rem 0;white-space:pre-wrap}}time{{color:#6d6374;font-size:.8em;margin-right:.6em}}</style><h1>{0}</h1>\n", safe(title));
    for l in lines {
        let file = l.file.as_ref().map(|f| format!(" <a href=\"{}\">file</a>", safe(f))).unwrap_or_default();
        out.push_str(&format!("<p><time>{}</time><b>{}</b> {}{file}</p>\n", stamp(l.time), safe(&l.who), safe(&l.text)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_patterns() {
        assert!(super::super::lists::fits("*", "example.org") && super::super::lists::fits("*.example.org", "a.example.org") && super::super::lists::fits("EXAMPLE.org", "example.org") && super::super::lists::fits("a?c", "abc"));
        assert!(!super::super::lists::fits("*.example.org", "example.org") && !super::super::lists::fits("example.org", "example.org.evil") && !super::super::lists::fits("", "a"));
    }

    #[test]
    fn exports_cannot_carry_markup() {
        let page = as_html("<b>", &[Line { time: 0, who: "<i>".into(), text: "<script>x</script>".into(), file: Some("a\"onclick=\"".into()) }]);
        assert!(!page.contains("<script>") && !page.contains("<i>") && !page.contains("a\"onclick"));
    }
}
