//! Finding messages and people, and looking at linked pages.
use super::{Shared, event_text, rooms};
use crate::model::*;
use anyhow::Result;
use futures_util::StreamExt;
use matrix_sdk::{Client, ruma::{RoomId, api::client::{filter::RoomEventFilter, search::search_events::v3 as server}}};
use serde_json::Value;
use std::collections::BTreeSet;

const MOST: usize = 100;

/// Encrypted rooms can only be searched here, in the index of what this
/// device has read. For the others the server knows the whole history.
pub async fn messages(client: &Client, shared: &Shared, query: String, room: Option<String>) -> Result<()> {
    shared.update(|s| s.search = Search { query: query.clone(), results: Vec::new(), running: true });
    let (local, remote) = tokio::join!(indexed(client, &query, room.as_deref()), asked(client, &query, room.as_deref()));
    if let Err(e) = &remote { tracing::info!("the server couldn't search: {e:#}"); }
    let mut seen = BTreeSet::new();
    let mut results: Vec<Found> = local.as_ref().map(Clone::clone).unwrap_or_default().into_iter().chain(remote.unwrap_or_default()).filter(|f| seen.insert(f.event_id.clone())).collect();
    results.sort_by_key(|f| std::cmp::Reverse(f.time_ms));
    results.truncate(MOST);
    shared.update(|s| if s.search.query == query { s.search.results = results; s.search.running = false; });
    local.map(drop)
}

async fn found(client: &Client, room: &RoomId, event: &Value) -> Option<Found> {
    let text = event_text(event);
    let room = client.get_room(room)?;
    (!text.is_empty()).then_some(())?;
    Some(Found { room: room.room_id().to_string(), event_id: event["event_id"].as_str()?.into(), sender: rooms::name(&room, event["sender"].as_str()?).await, time_ms: event["origin_server_ts"].as_u64()?, text })
}

async fn indexed(client: &Client, query: &str, only: Option<&str>) -> Result<Vec<Found>> {
    let mut results = Vec::new();
    match only.and_then(|id| client.get_room(&RoomId::parse(id).ok()?)) {
        Some(room) => {
            let mut pages = Box::pin(room.search_messages_events(query.to_owned()));
            while results.len() < MOST && let Some(page) = pages.next().await {
                for event in page? { if let Ok(v) = serde_json::from_str(event.raw().json().get()) { results.extend(found(client, room.room_id(), &v).await); } }
            }
        }
        None => {
            let mut pages = Box::pin(client.search_messages(query.to_owned()).build_events());
            while results.len() < MOST && let Some(page) = pages.next().await {
                for (id, event) in page? { if let Ok(v) = serde_json::from_str(event.raw().json().get()) { results.extend(found(client, &id, &v).await); } }
            }
        }
    }
    Ok(results)
}

async fn asked(client: &Client, query: &str, only: Option<&str>) -> Result<Vec<Found>> {
    let mut filter = RoomEventFilter::empty();
    if let Some(id) = only { filter.rooms = Some(vec![RoomId::parse(id)?]); }
    let mut criteria = server::Criteria::new(query.to_owned());
    (criteria.filter, criteria.order_by) = (filter, Some(server::OrderBy::Recent));
    let mut categories = server::Categories::new();
    categories.room_events = Some(criteria);
    let response = client.send(server::Request::new(categories)).await?;
    let mut results = Vec::new();
    for hit in response.search_categories.room_events.results {
        let Some(event) = hit.result.and_then(|e| serde_json::from_str::<Value>(e.json().get()).ok()) else { continue };
        let Some(room) = event["room_id"].as_str().and_then(|r| RoomId::parse(r).ok()) else { continue };
        results.extend(found(client, &room, &event).await);
    }
    Ok(results)
}

pub async fn people(client: &Client, shared: &Shared, term: String) -> Result<()> {
    let found = client.search_users(&term, 20).await?.results.into_iter().map(|u| MemberRow {
        name: u.display_name.unwrap_or_else(|| u.user_id.to_string()), user_id: u.user_id.to_string(), avatar: u.avatar_url.map(|a| a.to_string()), power: 0, invited: false,
    }).collect();
    shared.update(|s| s.people_found = found);
    Ok(())
}

/// Asks the server about a page, so its owner doesn't learn who looked.
pub async fn link(client: &Client, shared: &Shared, url: String) -> Result<()> {
    shared.update(|s| { if s.links.len() > 300 { s.links.clear(); } s.links.insert(url.clone(), None); });
    let Some(raw) = client.media().get_media_preview(&url, None).await? else { return Ok(()) };
    let data: Value = serde_json::from_str(raw.get())?;
    let short = |key: &str, most: usize| data[key].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect::<String>();
    let preview = LinkPreview { url: url.clone(), title: short("og:title", 120), text: short("og:description", 240), site: short("og:site_name", 60), image: data["og:image"].as_str().filter(|i| i.starts_with("mxc://")).map(str::to_owned) };
    if !preview.title.is_empty() { shared.update(|s| { s.links.insert(url, Some(preview)); }); }
    Ok(())
}
