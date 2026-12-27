//! Everything that is sent besides plain text.
use super::{Open, pictures};
use crate::model::Sticker;
use anyhow::{Context, Result};
use matrix_sdk::{
    Room, attachment::{AttachmentInfo, BaseAudioInfo, BaseFileInfo, BaseImageInfo, BaseVideoInfo},
    ruma::{
        EventId, OwnedEventId, events::{
            poll::{start::PollKind, unstable_end::UnstablePollEndEventContent, unstable_start::{NewUnstablePollStartEventContent, UnstablePollAnswer, UnstablePollAnswers, UnstablePollStartContentBlock, UnstablePollStartEventContent}},
            room::{ImageInfo, message::{MessageType, RoomMessageEventContent, RoomMessageEventContentWithoutRelation}}, sticker::{StickerEventContent, StickerMediaSource},
        },
    },
};
use matrix_sdk_ui::{spaces::SpaceService, timeline::AttachmentConfig};
use std::{path::{Path, PathBuf}, time::Duration};

#[derive(Clone, Debug)]
pub enum Action {
    /// Text that already has its formatting.
    Formatted { plain: String, html: Option<String>, emote: bool },
    Poll { question: String, answers: Vec<String>, max: u32, secret: bool },
    EndPoll(String),
    Location { lat: f64, lon: f64, label: String },
    Sticker(Sticker),
    File { path: PathBuf, caption: String, /** Without what a photo tells about where it was made. */ clean: bool },
    Voice { path: PathBuf, length_ms: u64, levels: Vec<f32> },
    Forward { event_id: String, to: String },
    Retry,
    GiveUp(String),
}

pub fn text(plain: String, html: Option<String>, emote: bool) -> RoomMessageEventContentWithoutRelation {
    use RoomMessageEventContentWithoutRelation as Content;
    match (html, emote) {
        (Some(html), false) => Content::text_html(plain, html),
        (None, false) => Content::text_plain(plain),
        (html, true) => Content::new(MessageType::Emote(match html {
            Some(html) => matrix_sdk::ruma::events::room::message::EmoteMessageEventContent::html(plain, html),
            None => matrix_sdk::ruma::events::room::message::EmoteMessageEventContent::plain(plain),
        })),
    }
}

pub(super) async fn send(open: &Open, action: Action, reply_to: Option<OwnedEventId>) -> Result<()> {
    let timeline = &open.timeline;
    match action {
        Action::Formatted { plain, html, emote } => {
            let mentioned = super::mentions(&plain);
            let content = text(plain, html, emote).add_mentions(mentioned);
            match reply_to { Some(id) => { timeline.send_reply(content, id).await?; } None => { timeline.send(RoomMessageEventContent::from(content).into()).await?; } }
        }
        Action::Poll { question, answers, max, secret } => {
            let answers: Vec<_> = answers.into_iter().map(|a| UnstablePollAnswer::new(format!("{:016x}", rand::random::<u64>()), a)).collect();
            let fallback = format!("{question}\n{}", answers.iter().enumerate().map(|(i, a)| format!("{}. {}", i + 1, a.text)).collect::<Vec<_>>().join("\n"));
            let mut block = UnstablePollStartContentBlock::new(question, UnstablePollAnswers::try_from(answers).context("a poll needs between 1 and 20 answers")?);
            block.max_selections = max.max(1).into();
            block.kind = if secret { PollKind::Undisclosed } else { PollKind::Disclosed };
            timeline.send(UnstablePollStartEventContent::New(NewUnstablePollStartEventContent::plain_text(fallback, block)).into()).await?;
        }
        Action::EndPoll(id) => { timeline.send(UnstablePollEndEventContent::new("The poll has ended", EventId::parse(id)?).into()).await?; }
        Action::Location { lat, lon, label } => {
            let uri = format!("geo:{lat:.6},{lon:.6}");
            let body = format!("{} {uri}", if label.is_empty() { "Location" } else { &label });
            timeline.send_location(body, uri, (!label.is_empty()).then_some(label), None, None, reply_to).await?;
        }
        Action::Sticker(s) => {
            let content = StickerEventContent::with_source(s.name, ImageInfo::new(), match pictures::source(&s.source)? {
                matrix_sdk::ruma::events::room::MediaSource::Plain(uri) => StickerMediaSource::Plain(uri),
                matrix_sdk::ruma::events::room::MediaSource::Encrypted(file) => StickerMediaSource::Encrypted(file),
            });
            timeline.send(content.into()).await?;
        }
        Action::File { path, caption, clean } => {
            use matrix_sdk_ui::timeline::AttachmentSource;
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            let info = describe(&path, &mime).await;
            let caption = (!caption.is_empty()).then(|| matrix_sdk::ruma::events::room::message::TextMessageEventContent::markdown(caption));
            let cleaned = if clean && mime.type_() == mime_guess::mime::IMAGE {
                let path = path.clone();
                tokio::task::spawn_blocking(move || super::clean::picture(&std::fs::read(path).ok()?)).await?
            } else { None };
            let source = match cleaned { Some(bytes) => AttachmentSource::Data { bytes, filename: path.file_name().unwrap_or_default().to_string_lossy().into_owned() }, None => path.into() };
            timeline.send_attachment(source, mime, AttachmentConfig { info, caption, in_reply_to: reply_to, ..Default::default() }).await.context("upload failed")?;
        }
        Action::Voice { path, length_ms, levels } => {
            let size = tokio::fs::metadata(&path).await?.len();
            let info = AttachmentInfo::Voice(BaseAudioInfo { duration: Some(Duration::from_millis(length_ms)), size: size.try_into().ok(), waveform: Some(levels) });
            timeline.send_attachment(path.clone(), "audio/ogg".parse()?, AttachmentConfig { info: Some(info), in_reply_to: reply_to, ..Default::default() }).await.context("couldn't send the recording")?;
            // Queued uploads keep their own copy.
            let _ = tokio::fs::remove_file(path).await;
        }
        Action::Forward { event_id, to } => {
            let client = timeline.room().client();
            let target = client.get_room(&matrix_sdk::ruma::RoomId::parse(to)?).context("that room isn't available")?;
            forward(timeline.room(), &event_id, &target).await?;
        }
        Action::Retry => { timeline.room().send_queue().set_enabled(true); }
        Action::GiveUp(key) => {
            let items = timeline.items().await;
            let handle = items.iter().find(|i| i.unique_id().0 == key).and_then(|i| i.as_event()?.local_echo_send_handle()).context("that message was already sent")?;
            handle.abort().await?;
        }
    }
    Ok(())
}

/// Copies a message without what tied it to its conversation.
async fn forward(from: &Room, event_id: &str, to: &Room) -> Result<()> {
    let event = from.load_or_fetch_event(&EventId::parse(event_id)?, None).await?;
    let kind: String = event.raw().get_field("type")?.context("that event has no type")?;
    let mut content: serde_json::Value = event.raw().get_field("content")?.context("that message is empty")?;
    if let Some(edited) = content.get_mut("m.new_content") { content = edited.take(); }
    if let Some(fields) = content.as_object_mut() { fields.remove("m.relates_to"); fields.remove("m.mentions"); }
    anyhow::ensure!(kind == "m.room.message" || kind == "m.sticker" || kind == "org.matrix.msc3381.poll.start", "that can't be forwarded");
    to.send_queue().send_raw(matrix_sdk::ruma::serde::Raw::new(&content)?.cast_unchecked(), kind).await?;
    Ok(())
}

async fn describe(path: &Path, mime: &mime_guess::Mime) -> Option<AttachmentInfo> {
    let size = tokio::fs::metadata(path).await.ok()?.len().try_into().ok();
    let owned = path.to_owned();
    Some(match mime.type_() {
        mime_guess::mime::IMAGE => {
            let found = tokio::task::spawn_blocking(move || image::ImageReader::open(owned).ok()?.with_guessed_format().ok()?.into_dimensions().ok()).await.ok()??;
            AttachmentInfo::Image(BaseImageInfo { width: Some(found.0.into()), height: Some(found.1.into()), size, ..Default::default() })
        }
        mime_guess::mime::VIDEO => {
            let found = crate::media::probe(path).await.unwrap_or_default();
            AttachmentInfo::Video(BaseVideoInfo { duration: Some(Duration::from_millis(found.length_ms)), width: Some(found.width.into()), height: Some(found.height.into()), size, ..Default::default() })
        }
        mime_guess::mime::AUDIO => {
            let found = crate::media::probe(path).await.unwrap_or_default();
            AttachmentInfo::Audio(BaseAudioInfo { duration: Some(Duration::from_millis(found.length_ms)), size, waveform: None })
        }
        _ => AttachmentInfo::File(BaseFileInfo { size }),
    })
}

/// Stickers and small pictures from packs in this room, its spaces, and ones the user turned on.
pub async fn stickers(room: &Room) -> Result<Vec<Sticker>> {
    let spaces = SpaceService::new(room.client()).await;
    let packs = matrix_sdk_ui::image_packs::available_image_packs(room, &spaces).await?;
    Ok(packs.into_iter().filter(|p| p.is_sticker_pack() || p.is_emoticon_pack()).flat_map(|p| {
        let (alone, inline) = (p.is_sticker_pack(), p.is_emoticon_pack());
        let pack = p.content.pack.display_name.clone().unwrap_or_else(|| "Stickers".into());
        p.content.images.into_iter().map(move |(code, image)| Sticker { name: image.body.clone().unwrap_or_else(|| code.clone()), source: image.url.to_string(), pack: pack.clone(), code, alone, inline })
    }).collect())
}
