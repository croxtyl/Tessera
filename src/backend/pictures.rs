//! Downloads, decrypts and decodes pictures, away from the interface.
use super::Shared;
use crate::model::{LARGE, Frame, Picture, picture_key};
use anyhow::Result;
use matrix_sdk::{Client, media::{MediaFormat, MediaRequestParameters, MediaThumbnailSettings}, ruma::{OwnedMxcUri, events::room::MediaSource}};
use std::{sync::{Arc, LazyLock}, time::{Duration, Instant}};
use tokio::sync::Semaphore;

/// How much decoded pictures may take, here or on the graphics card, and what is left when that is too much.
const FULL: usize = 48 << 20;
const TRIMMED: usize = 32 << 20;
/// What was drawn this shortly before the last one, in milliseconds, is still in sight. Without it, it would only be loaded again.
const SIGHT: u64 = 3_000;
static SLOTS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(4));
/// Decoding is the memory peak: a photo from a phone takes fifty megabytes for a moment.
static DECODERS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(2));

pub fn source(text: &str) -> Result<MediaSource> {
    if text.starts_with("mxc://") { Ok(MediaSource::Plain(OwnedMxcUri::from(text))) } else { Ok(serde_json::from_str(text)?) }
}

/// Forgets what wasn't looked at for the longest time.
fn trim(pictures: &mut std::collections::BTreeMap<String, Picture>) {
    let weight = |p: &Picture| if let Picture::Ready(f) | Picture::Drawn(f) = p { f.width as usize * f.height as usize * 4 } else { 0 };
    let mut total: usize = pictures.values().map(weight).sum();
    if total <= FULL && pictures.len() < 5_000 { return; }
    let last = pictures.values().map(|p| if let Picture::Ready(f) | Picture::Drawn(f) = p { f.used() } else { 0 }).max().unwrap_or(0);
    let mut order: Vec<(u64, String, usize)> = pictures.iter().filter_map(|(k, p)| match p { Picture::Ready(f) | Picture::Drawn(f) if f.used() + SIGHT > last => None, Picture::Ready(f) | Picture::Drawn(f) => Some((f.used(), k.clone(), weight(p))), Picture::Failed(_) => Some((0, k.clone(), 0)), Picture::Loading => None }).collect();
    order.sort_unstable();
    for (used, key, size) in order {
        if total <= TRIMMED && used > 0 { break; }
        total -= size;
        pictures.remove(&key);
    }
}

pub fn load(client: Client, shared: Shared, source: String, size: u32) {
    let key = picture_key(&source, size).into_owned();
    // Asked for again before the answer came.
    let mut new = false;
    shared.update(|s| if !matches!(s.pictures.get(&key), Some(Picture::Loading | Picture::Ready(_))) { new = true; s.pictures.insert(key.clone(), Picture::Loading); });
    if !new { return; }
    tokio::spawn(async move {
        let _slot = SLOTS.acquire().await;
        let picture = match fetch(&client, &source, size).await {
            Ok(frame) => Picture::Ready(Arc::new(frame)),
            Err(e) => { tracing::info!("picture unavailable: {e:#}"); Picture::Failed(crate::model::now_ms()) }
        };
        shared.update(|s| { s.pictures.insert(key, picture); trim(&mut s.pictures); });
    });
}

/// Plays an animated picture for as long as it is drawn. Only the step that is due is ever decoded, as all of them
/// together can take hundreds of megabytes.
pub async fn moving(client: &Client, shared: &Shared, key: &str) -> Result<()> {
    let bytes = client.media().get_media_content(&MediaRequestParameters { source: source(key)?, format: MediaFormat::File }, true).await?;
    let (shared, key) = (shared.clone(), key.to_owned());
    tokio::task::spawn_blocking(move || {
        let mut seen = Instant::now();
        play(&bytes, |frame| {
            let mut on = false;
            shared.change(|s| {
                let Some(i) = s.moving.iter().position(|m| m.0 == key) else { return false };
                // Nothing has drawn a step yet that was never touched.
                if s.moving[i].1.as_ref().is_none_or(|last| last.used() > 0) { seen = Instant::now(); }
                on = seen.elapsed() < UNSEEN;
                if on { s.moving[i].1 = Some(frame); } else { s.moving.remove(i); }
                on
            });
            on
        })
    }).await?
}

/// An animation that wasn't drawn for this long is over. It starts again when somebody looks.
const UNSEEN: Duration = Duration::from_secs(3);

fn steps(bytes: &[u8]) -> Result<Option<image::Frames<'_>>> {
    use image::{AnimationDecoder, ImageDecoder, ImageFormat, codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder}};
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(4_096), Some(4_096), Some(256 << 20));
    let data = std::io::Cursor::new(bytes);
    Ok(Some(match image::guess_format(bytes)? {
        ImageFormat::Gif => { let mut d = GifDecoder::new(data)?; d.set_limits(limits)?; d.into_frames() }
        ImageFormat::WebP => { let mut d = WebPDecoder::new(data)?; d.set_limits(limits)?; if !d.has_animation() { return Ok(None); } d.into_frames() }
        ImageFormat::Png => { let d = PngDecoder::with_limits(data, limits)?; if !d.is_apng()? { return Ok(None); } d.apng()?.into_frames() }
        _ => return Ok(None),
    }))
}

/// Shows one step after the other, over and over, until `show` has enough. Does nothing if the picture doesn't move.
fn play(bytes: &[u8], mut show: impl FnMut(Arc<Frame>) -> bool) -> Result<()> {
    // Never the same as in an earlier turn, so that nothing old is taken for it.
    let (mut serial, mut due) = (crate::model::now_ms(), Instant::now());
    loop {
        let Some(frames) = steps(bytes)? else { return Ok(()) };
        // What is there can be shown even if the end is missing.
        let mut frames = frames.map_while(Result::ok).peekable();
        let mut count = 0;
        while let Some(frame) = frames.next() {
            count += 1;
            if count == 1 && frames.peek().is_none() { return Ok(()); }
            let (above, below) = frame.delay().numer_denom_ms();
            let picture = image::DynamicImage::ImageRgba8(frame.into_buffer());
            let picture = if picture.width().max(picture.height()) > 800 { picture.thumbnail(800, 800) } else { picture }.into_rgba8();
            serial += 1;
            let frame = Frame::new(serial, picture.width(), picture.height(), picture.into_raw());
            frame.touch(0);
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            if !show(Arc::new(frame)) { return Ok(()); }
            // Browsers slow down pictures that claim to have no pause at all.
            let pause = above / below.max(1);
            due = due.max(Instant::now() - Duration::from_millis(100)) + Duration::from_millis(u64::from(if pause < 20 { 100 } else { pause }));
        }
        if count == 0 { return Ok(()); }
    }
}

async fn fetch(client: &Client, key: &str, size: u32) -> Result<Frame> {
    let source = source(key)?;
    // Servers can't resize what they can't read.
    let format = if size > LARGE || matches!(source, MediaSource::Encrypted(_)) { MediaFormat::File } else { MediaFormat::Thumbnail(MediaThumbnailSettings::new(size.into(), size.into())) };
    let small = matches!(format, MediaFormat::Thumbnail(_));
    let get = async |format| {
        let bytes = client.media().get_media_content(&MediaRequestParameters { source: source.clone(), format }, true).await?;
        let _turn = DECODERS.acquire().await;
        tokio::task::spawn_blocking(move || decode(&bytes, size)).await?
    };
    match get(format).await {
        // Some servers can't make every picture smaller, or do it in a format that isn't known here.
        Err(e) if small && e.downcast_ref::<matrix_sdk::Error>().is_none_or(|e| e.as_client_api_error().is_some()) => get(MediaFormat::File).await,
        found => found,
    }
}

fn decode(bytes: &[u8], size: u32) -> Result<Frame> {
    let picture = crate::media::read_picture(bytes)?;
    let picture = if picture.width().max(picture.height()) > size { picture.thumbnail(size, size) } else { picture };
    let pixels = picture.into_rgba8();
    Ok(Frame::new(1, pixels.width(), pixels.height(), pixels.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_scaled_down_and_garbage_is_refused() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(400, 100, image::Rgba([9, 8, 7, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let frame = decode(png.get_ref(), 200).unwrap();
        assert_eq!((frame.width, frame.height, frame.pixels.len()), (200, 50, 200 * 50 * 4));
        assert!(decode(b"not a picture", 200).is_err());
    }

    #[test]
    fn moving_pictures_go_on_step_by_step() {
        let mut gif = Vec::new();
        {
            let mut out = image::codecs::gif::GifEncoder::new(&mut gif);
            for shade in [10u8, 200, 90] { out.encode_frame(image::Frame::from_parts(image::RgbaImage::from_pixel(8, 6, image::Rgba([shade, 0, 0, 255])), 0, 0, image::Delay::from_numer_denom_ms(50, 1))).unwrap(); }
        }
        let (mut seen, begun) = (Vec::new(), Instant::now());
        play(&gif, |f| { assert_eq!((f.width, f.height, f.used()), (8, 6, 0)); seen.push((f.serial, f.pixels[0])); seen.len() < 5 }).unwrap();
        // It starts over after the last one, and keeps its pace.
        assert_eq!(seen.iter().map(|s| s.1 / 50).collect::<Vec<_>>(), [0, 4, 1, 0, 4]);
        assert!(seen.windows(2).all(|w| w[0].0 < w[1].0) && begun.elapsed() >= Duration::from_millis(200));
        gif.truncate(gif.len() / 2);
        let mut left = 10;
        let _ = play(&gif, |_| { left -= 1; left > 0 });
        let mut single = Vec::new();
        image::codecs::gif::GifEncoder::new(&mut single).encode_frame(image::Frame::new(image::RgbaImage::new(8, 6))).unwrap();
        play(&single, |_| panic!("it doesn't move")).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
        assert!(steps(png.get_ref()).unwrap().is_none() && steps(b"junk").is_err());
    }

    #[test]
    fn the_least_used_pictures_go_first() {
        let mut kept = std::collections::BTreeMap::new();
        for i in 0..20u64 { let frame = Frame::new(1, 2 << 10, 1 << 10, Vec::new()); frame.touch((i + 1) * 10_000); kept.insert(i.to_string(), if i % 2 == 0 { Picture::Ready(Arc::new(frame)) } else { Picture::Drawn(Arc::new(frame)) }); }
        kept.insert("waiting".into(), Picture::Loading);
        trim(&mut kept);
        assert!(kept.len() == 5 && kept.contains_key("19") && kept.contains_key("16") && !kept.contains_key("15") && kept.contains_key("waiting"));
        // However many there are, what is in sight stays.
        for i in 20..40u64 { let frame = Frame::new(1, 2 << 10, 1 << 10, Vec::new()); frame.touch(1_000_000 + i); kept.insert(i.to_string(), Picture::Drawn(Arc::new(frame))); }
        trim(&mut kept);
        assert!(kept.len() == 21 && !kept.contains_key("19"));
    }
}
