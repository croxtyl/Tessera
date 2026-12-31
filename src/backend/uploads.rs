//! Files on their way to the server. The SDK only shows a message once its file has arrived, so what happens until then is
//! kept in [`State::uploads`], and the conversation shows it from there.
use super::{Session, Shared, Task, compose::{self, Action}};
use crate::model::{Row, State, Upload};
use anyhow::Result;
use matrix_sdk::{
    Room, TransmissionProgress, attachment::AttachmentConfig, room::reply::{EnforceThread, Reply},
    ruma::{EventId, OwnedEventId, events::room::message::{AddMentions, ReplyWithinThread}},
};
use matrix_sdk_ui::timeline::Timeline as SdkTimeline;
use std::{collections::BTreeMap, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}, time::Duration};

/// How often the progress is told at most.
const PACE: Duration = Duration::from_millis(100);
/// The server has the message, but it didn't come back for so long. It may belong to a part of the room that isn't shown.
const ENOUGH: Duration = Duration::from_secs(10);

/// What is needed to send a file, also a second time.
#[derive(Clone)]
struct Job { room: Room, action: Action, reply: Option<(OwnedEventId, EnforceThread)> }

type Jobs = BTreeMap<u64, (Job, Task)>;

/// Those that aren't done. Dropping them stops them.
#[derive(Default)]
pub(super) struct Uploads(Arc<Mutex<Jobs>>);

/// Takes away what the conversation shows as a message by now.
pub(super) fn arrived(s: &mut State) {
    if s.uploads.iter().all(|u| u.event_id.is_none()) { return; }
    let rows = [Some(&s.timeline.rows), s.thread.as_ref().map(|t| &t.1.rows)];
    let there = |id: &str| rows.iter().flatten().any(|rows| rows.iter().rev().any(|r| matches!(r, Row::Message(m) if m.event_id.as_deref() == Some(id))));
    s.uploads.retain(|u| !u.event_id.as_deref().is_some_and(there));
}

/// As the timeline would do it: an answer in a thread stays there, and anything else follows its last message.
async fn answers(timeline: &SdkTimeline, reply_to: Option<OwnedEventId>, root: Option<&EventId>) -> Option<(OwnedEventId, EnforceThread)> {
    if let Some(id) = reply_to { return Some((id, if root.is_some() { EnforceThread::Threaded(ReplyWithinThread::Yes) } else { EnforceThread::MaybeThreaded })); }
    let root = root?;
    let last = timeline.items().await.iter().rev().find_map(|i| i.as_event()?.event_id().map(ToOwned::to_owned));
    Some((last.unwrap_or_else(|| root.to_owned()), EnforceThread::Threaded(ReplyWithinThread::No)))
}

impl Session {
    /// Shows the file in the conversation and begins to send it.
    pub(super) async fn upload(&self, shared: &Shared, action: Action, reply_to: Option<OwnedEventId>, thread: bool) -> Result<()> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let (Action::File { path, .. } | Action::Voice { path, .. }) = &action else { return Ok(()) };
        let timeline = self.open(thread)?;
        let (within, focus) = { let s = shared.state.lock().unwrap(); (s.thread.as_ref().filter(|_| thread).map(|t| t.0.clone()), s.timeline.focus.clone()) };
        // Around an older message from a thread, that thread is what the conversation shows.
        let within = match (within, focus) {
            (None, Some(focus)) if !thread => timeline.items().await.iter().filter_map(|i| i.as_event()).find(|e| e.event_id().is_some_and(|id| *id == *focus)).and_then(|e| e.content().thread_root()).map(|id| id.to_string()),
            (within, _) => within,
        };
        let root = within.as_deref().map(EventId::parse).transpose()?;
        let reply = answers(timeline, reply_to, root.as_deref()).await;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let upload = Upload {
            id, room: timeline.room().room_id().to_string(), thread: within, name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(), voice: matches!(action, Action::Voice { .. }),
            size: tokio::fs::metadata(path).await.map_or(0, |m| m.len()), ..Upload::default()
        };
        shared.update(|s| s.uploads.push(upload));
        self.uploads.begin(shared, id, Job { room: timeline.room().clone(), action, reply });
        Ok(())
    }
}

impl Uploads {
    fn begin(&self, shared: &Shared, id: u64, job: Job) {
        // Without holding on to the others, or they would never be dropped.
        let (all, status, work) = (Arc::downgrade(&self.0), shared.clone(), job.clone());
        // Held until the task is in its place, as a small file may be done before that.
        let mut jobs = self.0.lock().unwrap();
        let task = Task(tokio::spawn(async move {
            match watched(&status, id, &work).await {
                Ok(event) => {
                    if let Action::Voice { path, .. } = &work.action { let _ = tokio::fs::remove_file(path).await; }
                    status.update(|s| { if let Some(u) = find(s, id) { (u.sent, u.event_id) = (u.total, Some(event.to_string())); } arrived(s); });
                    tokio::time::sleep(ENOUGH).await;
                    status.change(|s| { let before = s.uploads.len(); s.uploads.retain(|u| u.id != id); s.uploads.len() != before });
                    // The last thing that happens, as it ends this task.
                    if let Some(all) = all.upgrade() { all.lock().unwrap().remove(&id); }
                }
                Err(e) => {
                    tracing::warn!("a file wasn't sent: {e:#}");
                    let why = format!("upload failed: {e:#}");
                    status.update(|s| {
                        // Whoever is in another room by now wouldn't see it there.
                        if s.uploads.iter().any(|u| u.id == id && u.room != s.timeline.room) { s.error = Some(why.clone()); }
                        if let Some(u) = find(s, id) { u.error = Some(why); }
                    });
                }
            }
        }));
        jobs.insert(id, (job, task));
    }

    /// Sends one again that failed.
    pub(super) fn again(&self, shared: &Shared, id: u64) {
        let Some((job, _)) = self.0.lock().unwrap().remove(&id) else { return };
        shared.update(|s| if let Some(u) = find(s, id) { (u.sent, u.total, u.error) = (0, 0, None); });
        self.begin(shared, id, job);
    }

    /// Stops one, or forgets that it failed.
    pub(super) fn stop(&self, shared: &Shared, id: u64) {
        let job = self.0.lock().unwrap().remove(&id);
        // A recording is only kept for this.
        if let Some((Job { action: Action::Voice { path, .. }, .. }, _)) = &job { let _ = std::fs::remove_file(path); }
        shared.update(|s| s.uploads.retain(|u| u.id != id));
    }
}

fn find(s: &mut State, id: u64) -> Option<&mut Upload> { s.uploads.iter_mut().find(|u| u.id == id) }

/// Sends the file and tells how far it is.
async fn watched(shared: &Shared, id: u64, job: &Job) -> Result<OwnedEventId> {
    let progress = eyeball::SharedObservable::new(TransmissionProgress::default());
    let work = send(job, progress.clone());
    tokio::pin!(work);
    let mut pace = tokio::time::interval(PACE);
    loop {
        tokio::select! {
            done = &mut work => return done,
            _ = pace.tick() => {
                let now = progress.get();
                let now = (now.current as u64, now.total as u64);
                shared.change(|s| find(s, id).is_some_and(|u| { let before = (u.sent, u.total); (u.sent, u.total) = now; before != now }));
            }
        }
    }
}

async fn send(job: &Job, progress: eyeball::SharedObservable<TransmissionProgress>) -> Result<OwnedEventId> {
    let reply = job.reply.clone().map(|(event_id, enforce_thread)| Reply { event_id, enforce_thread, add_mentions: AddMentions::Yes });
    let compose::Attached { name, mime, bytes, info, caption } = compose::attached(&job.action).await?;
    // Better told now than after all of it was sent.
    if let Ok(most) = job.room.client().load_or_fetch_max_upload_size().await {
        anyhow::ensure!(bytes.len() as u64 <= u64::from(most), "the file is larger than this server allows");
    }
    let config = AttachmentConfig { info, caption, reply, ..Default::default() };
    let sent = job.room.send_attachment(name, &mime, bytes, config).with_send_progress_observable(progress).store_in_cache().await?;
    Ok(sent.event_id)
}
