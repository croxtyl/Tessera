//! Wire formats and key bookkeeping for MatrixRTC calls.
//!
//! Everything here is pure so it can be tested without a homeserver.
//! References: MSC4143 (MatrixRTC), MSC4195 (LiveKit transport), MSC4140
//! (delayed events), MSC4075 (call notifications).

use base64::{Engine, engine::general_purpose::{STANDARD, STANDARD_NO_PAD}};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const MEMBER_EVENT: &str = "org.matrix.msc3401.call.member";
pub const KEYS_LEGACY: &str = "io.element.call.encryption_keys";
pub const KEYS_STABLE: &str = "m.rtc.encryption_key";
/// Lifetime of one membership event; it is re-sent before this runs out.
pub const EXPIRY_MS: u64 = 4 * 60 * 60 * 1000;
/// The server publishes our leave event if we stop refreshing it for this long.
pub const LEAVE_DELAY_MS: u64 = 8_000;
pub const LEAVE_REFRESH_MS: u64 = 5_000;
/// A key younger than this is shared with newcomers instead of being replaced.
pub const KEY_GRACE_MS: u64 = 10_000;

#[derive(Clone, Debug)]
pub struct Member {
    pub user_id: String,
    pub device_id: String,
    pub member_id: String,
    pub created_ts: u64,
    /// Where their sound and pictures are: a token service (http), or a media server itself (ws).
    pub service_url: Option<String>,
    /// The homeserver that hands out tokens for a media server named directly.
    pub server_name: Option<String>,
    pub format: Format,
    /// The event that announced them; changes when it is renewed.
    pub event_id: String,
}

/// How someone announced that they are in the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Format { /** Room state. */ State, /** The first kind of sticky message, which some apps still send. */ Draft, /** Today's sticky message. */ Sticky }

/// The newer kind of membership: a message that the server keeps handing out.
pub const STICKY_EVENT: &str = "m.rtc.member";
pub const STICKY_DRAFT: &str = "org.matrix.msc4143.rtc.member";
pub const SLOT: &str = "m.call#ROOM";
pub const STICKY_MS: u64 = 60 * 60 * 1000;
pub const REACTION_EVENT: &str = "io.element.call.reaction";
pub const HAND: &str = "🖐️";


impl Member {
    /// Renewing an announcement doesn't make someone a different member.
    fn identity(&self) -> (&str, &str, &str, u64, Option<&str>, Format) { (&self.user_id, &self.device_id, &self.member_id, if self.format == Format::State { self.created_ts } else { 0 }, self.service_url.as_deref(), self.format) }

    /// Names the media server may know this member by.
    pub fn sfu_identities(&self) -> Vec<String> {
        let [plain, hashed, draft] = identities(&self.user_id, &self.device_id, &self.member_id);
        match self.format {
            Format::State => vec![plain, draft, hashed],
            Format::Draft => vec![draft],
            Format::Sticky if self.service_url.as_deref().is_some_and(is_media_server) => vec![hashed],
            Format::Sticky => vec![plain],
        }
    }
}

impl PartialEq for Member { fn eq(&self, other: &Self) -> bool { self.identity() == other.identity() } }
impl Eq for Member {}
impl PartialOrd for Member { fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(other)) } }
impl Ord for Member { fn cmp(&self, other: &Self) -> std::cmp::Ordering { self.identity().cmp(&other.identity()) } }

/// Every name a media server may give someone: plain from a token service, hashed from a homeserver, and hashed the
/// way the first draft did it.
pub fn identities(user_id: &str, device_id: &str, member_id: &str) -> [String; 3] {
    let hash = |parts: Value| STANDARD_NO_PAD.encode(Sha256::digest(parts.to_string()));
    [format!("{user_id}:{device_id}"), hash(json!([user_id, member_id])), hash(json!([user_id, device_id, member_id]))]
}

pub fn is_media_server(address: &str) -> bool { address.starts_with("wss://") || address.starts_with("ws://") }

/// The first usable address among the published transports, and who hands out tokens for it.
pub fn address<'a>(transports: impl IntoIterator<Item = &'a Value>) -> Option<(String, Option<String>)> {
    let usable: Vec<&Value> = transports.into_iter().filter(|t| matches!(t["type"].as_str(), Some("livekit" | "m.livekit"))).collect();
    let service = usable.iter().find_map(|t| t["livekit_service_url"].as_str()).map(|u| (u.trim_end_matches('/').to_owned(), None));
    service.or_else(|| usable.iter().find_map(|t| Some((t["url"].as_str().filter(|u| is_media_server(u))?.to_owned(), t["server_name"].as_str().map(str::to_owned)))))
}

/// The opposite of [`address`].
fn transport(kind: &str, address: &str, server_name: Option<&str>, room_id: &str) -> Value {
    if !is_media_server(address) { return json!({ "type": kind, "livekit_service_url": address, "livekit_alias": room_id }); }
    let mut direct = json!({ "type": kind, "url": address });
    if let Some(name) = server_name { direct["server_name"] = name.into(); }
    direct
}

/// The leading underscore keeps the key out of the namespace that only the
/// named user may write, except in room versions which lift that restriction.
pub fn state_key(user_id: &str, device_id: &str, room_version: &str) -> String {
    let key = format!("{user_id}_{device_id}_m.call");
    let owned_state = ["org.matrix.msc3757", "org.matrix.msc3779"].iter().any(|p| room_version.starts_with(p));
    if owned_state { key } else { format!("_{key}") }
}

pub fn membership(device_id: &str, member_id: &str, service: &(String, Option<String>), room_id: &str, expires: u64, created_ts: Option<u64>, video: bool) -> Value {
    let mut content = json!({
        "application": "m.call",
        "call_id": "",
        "scope": "m.room",
        "device_id": device_id,
        "membershipID": member_id,
        "expires": expires,
        "m.call.intent": if video { "video" } else { "audio" },
        "focus_active": { "type": "livekit", "focus_selection": "multi_sfu" },
        "foci_preferred": [transport("livekit", &service.0, service.1.as_deref(), room_id)],
    });
    if let Some(ts) = created_ts {
        content["created_ts"] = ts.into();
    }
    content
}

/// Reads a membership state event, returning `None` for leaves, other
/// applications, malformed content and memberships that ran out.
pub fn parse_member(sender: &str, content: &Value, event_ts: u64, now: u64) -> Option<Member> {
    if content.get("application")?.as_str()? != "m.call" || !matches!(content.get("call_id")?.as_str()?, "" | "ROOM") {
        return None;
    }
    let device_id = content.get("device_id")?.as_str()?.to_owned();
    let created_ts = content.get("created_ts").and_then(Value::as_u64).unwrap_or(event_ts);
    let expires = content.get("expires").and_then(Value::as_u64).unwrap_or(EXPIRY_MS);
    if created_ts.saturating_add(expires) <= now {
        return None;
    }
    let (service_url, server_name) = address(content.get("foci_preferred").and_then(Value::as_array).into_iter().flatten()).unzip();
    let member_id = content.get("membershipID").and_then(Value::as_str)
        .map_or_else(|| format!("{sender}:{device_id}"), str::to_owned);
    Some(Member { user_id: sender.to_owned(), device_id, member_id, created_ts, service_url, server_name: server_name.flatten(), format: Format::State, event_id: String::new() })
}

/// `member_id` is made up for each time we join. `key` is also the state key of the announcement for older apps, by
/// which newer ones see that the two are the same.
pub fn sticky_membership(user_id: &str, device_id: &str, member_id: &str, key: &str, service: &(String, Option<String>), room_id: &str, video: bool) -> Value {
    json!({
        "application": { "type": "m.call", "intent": if video { "m.video" } else { "m.audio" } },
        "slot_id": SLOT,
        "transports": { "published": [transport("m.livekit", &service.0, service.1.as_deref(), room_id)], "can_subscribe": ["m.livekit"] },
        "member": { "id": member_id, "user_id": user_id, "device_id": device_id, "membership": "join" },
        "msc4354_sticky_key": key,
    })
}

/// What replaces our membership when we leave.
pub fn sticky_leave(member_id: &str, key: &str) -> Value { json!({ "slot_id": SLOT, "member": { "id": member_id, "membership": "leave" }, "msc4354_sticky_key": key }) }

/// `device` is the one the event was encrypted by, if it was encrypted; a
/// membership that claims to be someone else's is refused.
pub fn parse_sticky(format: Format, sender: &str, device: Option<&str>, content: &Value, event_ts: u64) -> Option<Member> {
    if content["application"]["type"].as_str()? != "m.call" || content["slot_id"].as_str()? != SLOT { return None; }
    let member = &content["member"];
    if format == Format::Sticky && member["membership"] != "join" { return None; }
    let either = |a: &str, b: &str| member[a].as_str().or_else(|| member[b].as_str());
    let device_id = either("device_id", "claimed_device_id")?;
    if either("user_id", "claimed_user_id").is_some_and(|u| u != sender) || device.is_some_and(|d| d != device_id) { return None; }
    let published = content["transports"]["published"].as_array().or_else(|| content["rtc_transports"].as_array());
    let (service_url, server_name) = address(published.into_iter().flatten()).unzip();
    Some(Member { user_id: sender.into(), device_id: device_id.into(), member_id: member["id"].as_str()?.into(), created_ts: event_ts, service_url, server_name: server_name.flatten(), format, event_id: String::new() })
}

/// The emoji of a short reaction, and the membership it belongs to.
pub fn parse_reaction(content: &Value) -> Option<(String, String)> {
    let emoji = content["emoji"].as_str()?;
    // Shown large over the picture, so it has to be an emoji and nothing else.
    let emoji = emojis::get(emoji).map(|e| e.as_str().to_owned())?;
    Some((content["m.relates_to"]["event_id"].as_str()?.to_owned(), emoji))
}

pub fn reaction(membership: &str, emoji: &str) -> Value {
    let name = emojis::get(emoji).and_then(|e| e.shortcode()).unwrap_or("reaction");
    json!({ "m.relates_to": { "rel_type": "m.reference", "event_id": membership }, "emoji": emoji, "name": name })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaKey {
    pub user_id: String,
    pub device_id: String,
    pub member_id: String,
    pub index: u8,
    pub key: Vec<u8>,
}

/// The older message says some things twice, for apps that look in either place.
pub fn key_message(format: Format, room_id: &str, device_id: &str, member_id: &str, index: u8, key: &[u8]) -> Value {
    let media_key = json!({ "index": index, "key": STANDARD.encode(key) });
    let mut message = json!({ "room_id": room_id, "member_id": member_id, "media_key": media_key, "member": { "claimed_device_id": device_id } });
    if format != Format::Sticky {
        message["keys"] = media_key;
        message["member"]["id"] = member_id.into();
    }
    message
}

/// `sender` and `sender_device` must come from the decrypted Olm session. The
/// device named inside the message is only a claim, so a mismatch is refused.
pub fn parse_key_message(room_id: &str, sender: &str, sender_device: Option<&str>, content: &Value) -> Option<MediaKey> {
    if content["room_id"].as_str()? != room_id {
        return None;
    }
    let claimed = content["member"]["claimed_device_id"].as_str()?;
    if sender_device.is_some_and(|d| d != claimed) {
        return None;
    }
    let media = content.get("media_key").or_else(|| content.get("keys"))?;
    let key = STANDARD_NO_PAD.decode(media["key"].as_str()?.trim_end_matches('=')).ok().filter(|k| !k.is_empty())?;
    let member_id = content["member_id"].as_str().or_else(|| content["member"]["id"].as_str())
        .map_or_else(|| format!("{sender}:{claimed}"), str::to_owned);
    Some(MediaKey { user_id: sender.into(), device_id: claimed.into(), member_id, index: u8::try_from(media["index"].as_u64()?).ok()?, key })
}

#[derive(Debug, PartialEq, Eq)]
pub struct KeyUpdate {
    pub rotated: bool,
    pub send_to: Vec<Member>,
}

/// Decides when our own media key is replaced and who has to receive it.
pub struct OutboundKey {
    pub index: u8,
    pub key: [u8; 16],
    created: u64,
    shared: BTreeSet<Member>,
}

impl OutboundKey {
    pub fn new(now: u64) -> Self {
        Self { index: 0, key: rand::random(), created: now, shared: BTreeSet::new() }
    }

    /// `others` is everyone in the call apart from this device. Someone leaving
    /// always rotates the key, so they cannot decrypt what follows.
    pub fn update(&mut self, others: &[Member], now: u64) -> KeyUpdate {
        let current: BTreeSet<Member> = others.iter().cloned().collect();
        let left = self.shared.difference(&current).next().is_some();
        let joined: Vec<Member> = current.difference(&self.shared).cloned().collect();
        let stale = now.saturating_sub(self.created) >= KEY_GRACE_MS;
        let rotated = left || (!joined.is_empty() && stale);
        if rotated {
            self.index = self.index.wrapping_add(1);
            self.key = rand::random();
            self.created = now;
            self.shared.clear();
        }
        KeyUpdate { rotated, send_to: if rotated { current.into_iter().collect() } else { joined } }
    }

    /// Only call once delivery worked, so failures are retried next time.
    pub fn mark_shared(&mut self, members: &[Member]) {
        self.shared.extend(members.iter().cloned());
    }
}

pub const NOTIFY_EVENT: &str = "org.matrix.msc4075.rtc.notification";
pub const DECLINE_EVENT: &str = "org.matrix.msc4310.rtc.decline";
const RING_MS: u64 = 90_000;

/// Tells the room that a call has started, pointing at our membership.
pub fn ring(membership: &str, ring: bool, video: bool, now: u64) -> Value {
    json!({
        "m.mentions": { "user_ids": [], "room": true },
        "notification_type": if ring { "ring" } else { "notification" },
        "m.relates_to": { "rel_type": "m.reference", "event_id": membership },
        "m.call.intent": if video { "video" } else { "audio" },
        "sender_ts": now, "lifetime": RING_MS,
    })
}

/// When a received notification stops counting, whatever the sender claims:
/// a clock far from the server's is ignored and long lifetimes are cut.
pub fn ring_until(content: &Value, server_ts: u64) -> Option<u64> {
    let sent = content["sender_ts"].as_u64()?;
    let start = if sent.abs_diff(server_ts) > 20_000 { server_ts } else { sent };
    Some(start.saturating_add(content["lifetime"].as_u64()?.min(120_000)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(user: &str) -> Member {
        parse_member(user, &membership("DEV", &format!("{user}:DEV"), &("https://sfu.test/".into(), None), "!r:x", EXPIRY_MS, None, true), 1_000, 2_000).unwrap()
    }

    #[test]
    fn membership_survives_a_round_trip() {
        let m = member("@a:x");
        assert_eq!((m.device_id.as_str(), m.member_id.as_str(), m.created_ts), ("DEV", "@a:x:DEV", 1_000));
        assert_eq!(m.service_url.as_deref(), Some("https://sfu.test"));
        assert_eq!(m.sfu_identities()[0], "@a:x:DEV");
    }

    #[test]
    fn leaves_expired_and_foreign_memberships_are_ignored() {
        let live = membership("DEV", "@a:x:DEV", &("https://sfu.test".into(), None), "!r:x", 500, None, false);
        assert!(parse_member("@a:x", &live, 1_000, 1_499).is_some());
        assert!(parse_member("@a:x", &live, 1_000, 1_500).is_none());
        assert!(parse_member("@a:x", &json!({}), 1_000, 1_000).is_none());
        let mut other = live.clone();
        other["application"] = "m.whiteboard".into();
        assert!(parse_member("@a:x", &other, 1_000, 1_000).is_none());
    }

    #[test]
    fn every_kind_of_sticky_membership_is_read() {
        let at = |address: &str| (address.to_owned(), None);
        let ours = sticky_membership("@a:x", "DEV", "id", "key", &at("https://sfu.test/"), "!r:x", true);
        let m = parse_sticky(Format::Sticky, "@a:x", Some("DEV"), &ours, 5).unwrap();
        assert_eq!((m.device_id.as_str(), m.member_id.as_str(), m.service_url.as_deref()), ("DEV", "id", Some("https://sfu.test")));
        assert_eq!(m.sfu_identities(), ["@a:x:DEV"]);
        assert!(parse_sticky(Format::Sticky, "@a:x", None, &sticky_leave("id", "key"), 1).is_none());
        let mut left = ours.clone();
        left["member"]["membership"] = "leave".into();
        assert!(parse_sticky(Format::Sticky, "@a:x", None, &left, 1).is_none());

        let direct = sticky_membership("@a:x", "DEV", "id", "key", &("wss://sfu.test".into(), Some("x".into())), "!r:x", true);
        let m = parse_sticky(Format::Sticky, "@a:x", None, &direct, 5).unwrap();
        assert_eq!((m.service_url.as_deref(), m.server_name.as_deref()), (Some("wss://sfu.test"), Some("x")));
        assert_eq!(m.sfu_identities(), [identities("@a:x", "DEV", "id")[1].clone()]);

        let first = json!({ "application": { "type": "m.call" }, "slot_id": "m.call#ROOM", "transports": { "published": [{ "type": "livekit", "livekit_service_url": "https://s" }] }, "member": { "id": "i", "user_id": "@a:x", "device_id": "DEV" } });
        let second = json!({ "application": { "type": "m.call" }, "slot_id": "m.call#ROOM", "rtc_transports": [{ "type": "livekit", "livekit_service_url": "https://s" }], "member": { "id": "i", "claimed_user_id": "@a:x", "claimed_device_id": "DEV" } });
        let draft = |sender: &str, device: Option<&str>, content: &Value| parse_sticky(Format::Draft, sender, device, content, 1);
        assert_eq!(draft("@a:x", None, &first), draft("@a:x", None, &second));
        assert!(draft("@evil:x", None, &second).is_none() && draft("@a:x", Some("OTHER"), &second).is_none());
    }

    #[test]
    fn both_announcements_of_one_member_belong_together() {
        // What Element compares: the sticky key with the state key, and the key messages with the member's name.
        let (key, at) = (state_key("@a:x", "DEV", "12"), ("https://sfu.test".to_owned(), None));
        let sticky = sticky_membership("@a:x", "DEV", "id", &key, &at, "!r:x", true);
        assert_eq!((&sticky["msc4354_sticky_key"], &sticky_leave("id", &key)["msc4354_sticky_key"]), (&json!(key), &json!(key)));
        let state = parse_member("@a:x", &membership("DEV", "id", &at, "!r:x", EXPIRY_MS, None, true), 1, 2).unwrap();
        let sticky = parse_sticky(Format::Sticky, "@a:x", None, &sticky, 1).unwrap();
        assert_eq!((&state.member_id, &state.device_id, &state.service_url), (&sticky.member_id, &sticky.device_id, &sticky.service_url));
        // The media server knows us by one name only, which both have to lead to.
        assert_eq!(state.sfu_identities()[0], sticky.sfu_identities()[0]);
    }

    #[test]
    fn identities_are_those_of_the_call_service() {
        // Handed out by lk-jwt-service 0.11.0 for this member.
        assert_eq!(identities("@ann1584424x895462:tessera.test", "SUNGGUWVMA", "@ann1584424x895462:tessera.test:SUNGGUWVMA")[2], "zfVVNFAlBHDE3AFv8o7PPk5L4g8esXJHGzfyt9urej8");
    }

    #[test]
    fn reactions_are_emoji_only() {
        assert_eq!(parse_reaction(&reaction("$m", "🎉")), Some(("$m".into(), "🎉".into())));
        assert_eq!(parse_reaction(&reaction("$m", "a long insult")), None);
    }

    #[test]
    fn state_key_depends_on_room_version() {
        assert_eq!(state_key("@a:x", "DEV", "12"), "_@a:x_DEV_m.call");
        assert_eq!(state_key("@a:x", "DEV", "org.matrix.msc3757.10"), "@a:x_DEV_m.call");
    }

    #[test]
    fn key_message_checks_room_and_device() {
        let msg = key_message(Format::Sticky, "!r:x", "DEV", "id", 7, &[9; 16]);
        for msg in [&msg, &key_message(Format::State, "!r:x", "DEV", "id", 7, &[9; 16])] {
            let key = parse_key_message("!r:x", "@a:x", Some("DEV"), msg).unwrap();
            assert_eq!((key.index, key.member_id.as_str(), key.key), (7, "id", vec![9; 16]));
        }
        assert!(parse_key_message("!other:x", "@a:x", Some("DEV"), &msg).is_none());
        assert!(parse_key_message("!r:x", "@a:x", Some("EVIL"), &msg).is_none());
    }

    #[test]
    fn key_is_shared_early_and_rotated_late() {
        let (a, b) = (member("@a:x"), member("@b:x"));
        let mut key = OutboundKey::new(0);
        let first = key.update(std::slice::from_ref(&a), 1);
        assert_eq!(first, KeyUpdate { rotated: false, send_to: vec![a.clone()] });
        // Not marked as shared: delivery failed, so it is offered again.
        assert_eq!(key.update(std::slice::from_ref(&a), 2).send_to.len(), 1);
        key.mark_shared(&first.send_to);
        assert!(key.update(std::slice::from_ref(&a), KEY_GRACE_MS * 5).send_to.is_empty());
        let late = key.update(&[a.clone(), b.clone()], KEY_GRACE_MS);
        assert!(late.rotated && late.send_to.len() == 2 && key.index == 1);
    }

    #[test]
    fn leaving_always_rotates_and_the_index_wraps() {
        let (a, b) = (member("@a:x"), member("@b:x"));
        let mut key = OutboundKey::new(0);
        key.index = 255;
        key.mark_shared(&[a.clone(), b]);
        let old = key.key;
        let update = key.update(std::slice::from_ref(&a), 1);
        assert_eq!(update, KeyUpdate { rotated: true, send_to: vec![a] });
        assert!(key.index == 0 && key.key != old);
    }

    #[test]
    fn a_ring_ends_even_if_the_sender_lies() {
        let content = ring("$member", true, false, 1_000_000);
        assert_eq!(content["notification_type"], "ring");
        assert_eq!(ring_until(&content, 1_000_500), Some(1_090_000));
        assert_eq!(ring_until(&content, 5_000_000), Some(5_090_000));
        assert_eq!(ring_until(&json!({ "sender_ts": 1, "lifetime": u64::MAX }), 1), Some(120_001));
        assert_eq!(ring_until(&json!({ "lifetime": 5 }), 1), None);
    }
}
