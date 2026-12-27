//! Widgets run in a program of their own, so the web engine is only loaded
//! while one is open. This side decides what a widget may do.
use super::Shared;
use crate::model::{Widget, WidgetAsk};
use anyhow::{Context, Result};
use matrix_sdk::{Room, widget::{Capabilities, CapabilitiesProvider, ClientProperties, Filter, MessageLikeEventFilter, StateEventFilter, WidgetDriver, WidgetSettings}};
use std::{process::Stdio, sync::{Arc, Mutex}};
use tokio::{io::{AsyncBufReadExt, AsyncWriteExt, BufReader}, sync::oneshot};

/// What the window's program says when the page has loaded.
const LOADED: &str = "loaded";

/// Where the user's decision is awaited.
#[derive(Clone, Default)]
pub(super) struct Answer(Arc<Mutex<Option<oneshot::Sender<bool>>>>);
impl Answer { pub fn give(&self, yes: bool) { if let Some(tx) = self.0.lock().unwrap().take() { let _ = tx.send(yes); } } }

struct Asking { name: String, shared: Shared }

impl CapabilitiesProvider for Asking {
    async fn acquire_capabilities(&self, wanted: Capabilities) -> Capabilities {
        let wants = describe(&wanted);
        if wants.is_empty() { return wanted; }
        let (tx, rx) = oneshot::channel();
        *self.shared.widget.0.lock().unwrap() = Some(tx);
        self.shared.update(|s| s.widget_ask = Some(WidgetAsk { name: self.name.clone(), wants }));
        if rx.await.unwrap_or(false) { wanted } else { Capabilities::default() }
    }
}

/// Every single thing a widget asks for, in words.
fn describe(c: &Capabilities) -> Vec<String> {
    let name = |f: &Filter| match f {
        Filter::MessageLike(MessageLikeEventFilter::WithType(t)) => format!("messages of the kind “{t}”"),
        Filter::MessageLike(MessageLikeEventFilter::RoomMessageWithMsgtype(t)) => format!("chat messages of the kind “{t}”"),
        Filter::State(StateEventFilter::WithType(t)) => format!("room settings of the kind “{t}”"),
        Filter::State(StateEventFilter::WithTypeAndStateKey(t, key)) => format!("the room setting “{t}” for “{key}”"),
        Filter::ToDevice(f) => format!("device messages of the kind “{}”", f.event_type),
    };
    let mut wants: Vec<String> = c.read.iter().map(|f| format!("Read {}", name(f))).chain(c.send.iter().map(|f| format!("Send {} as you", name(f)))).collect();
    for (on, text) in [
        (c.send_delayed_event || c.update_delayed_event, "Send messages as you at a later time"), (c.download_file, "Download files from this room"),
        (c.send_sticky_event, "Send messages as you that stay in the room for a while"), (c.receive_sticky_event, "Read messages that stay in the room for a while"),
        (c.rtc_transports || c.rtc_livekit_get_token || c.rtc_livekit_delegate_delayed_leave, "Take part in calls as you"),
    ] { if on { wants.push(text.into()); } }
    wants.sort();
    wants.dedup();
    wants
}

pub(super) async fn run(room: Room, widget: Widget, shared: Shared) {
    if let Err(e) = talk(room, widget, &shared).await { shared.update(|s| s.error = Some(format!("The widget stopped: {e:#}"))); }
    shared.widget.give(false);
    shared.update(|s| s.widget_ask = None);
}

async fn talk(room: Room, widget: Widget, shared: &Shared) -> Result<()> {
    let settings = WidgetSettings::new(widget.id.clone(), !widget.wait_for_load, &widget.url).context("the widget's address is invalid")?;
    let mut url = settings.generate_webview_url(&room, ClientProperties::new("tessera", None, None)).await.context("the widget's address is invalid")?;
    // Widgets learn from their address who they are and whom to talk to.
    let page = url.origin().ascii_serialization();
    for (name, value) in [("widgetId", widget.id.as_str()), ("parentUrl", &page)] {
        if !url.query_pairs().any(|(n, _)| n == name) { url.query_pairs_mut().append_pair(name, value); }
    }
    anyhow::ensure!(url.scheme() == "https" || url.host_str().is_some_and(|h| matches!(h, "localhost" | "127.0.0.1")), "widgets have to use https");
    let program = std::env::var_os("TESSERA_WIDGET_HOST").map_or_else(|| std::env::current_exe().map(|p| p.with_file_name(format!("tessera-widget{}", std::env::consts::EXE_SUFFIX))), |p| Ok(p.into()))?;
    let mut child = tokio::process::Command::from(crate::desktop::program(&program)).stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true).spawn().with_context(|| format!("{} is missing", program.display()))?;
    let (mut to, from) = (child.stdin.take().context("no input")?, child.stdout.take().context("no output")?);
    let line = |value: String| value.replace('\n', " ") + "\n";
    to.write_all(line(serde_json::json!({ "url": url.as_str(), "title": widget.name }).to_string()).as_bytes()).await?;
    let (driver, handle) = WidgetDriver::new(settings);
    let name = if widget.name.is_empty() { url.host_str().unwrap_or("widget").to_owned() } else { widget.name };
    let mut lines = BufReader::new(from).lines();
    // Most widgets are spoken to once their page is there; before that nobody would
    // hear the question. The others say themselves when they are ready.
    if widget.wait_for_load {
        loop {
            match lines.next_line().await? {
                Some(line) if line == LOADED => break,
                Some(line) => { handle.send(line); }
                None => return Ok(()),
            }
        }
    }
    tokio::select! {
        _ = driver.run(room, Asking { name, shared: shared.clone() }) => {}
        // Ends when the window is closed.
        r = async { while let Some(line) = lines.next_line().await? { if line != LOADED && !handle.send(line) { break; } } Ok::<_, anyhow::Error>(()) } => r?,
        r = async { while let Some(message) = handle.recv().await { to.write_all(line(message).as_bytes()).await?; } Ok::<_, anyhow::Error>(()) } => r?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_wish_is_named() {
        let c = Capabilities { read: vec![Filter::MessageLike(MessageLikeEventFilter::WithType("m.room.message".into()))], send: vec![Filter::State(StateEventFilter::WithType("m.room.topic".into()))], download_file: true, ..Capabilities::default() };
        let wants = describe(&c);
        assert_eq!(wants.len(), 3);
        assert!(wants[1].starts_with("Read messages") && wants[2].contains("m.room.topic"), "{wants:?}");
        assert!(describe(&Capabilities::default()).is_empty());
    }
}
