//! Downloads, decrypts and decodes pictures, away from the interface.
use super::Shared;
use crate::model::{LARGE, Frame, Moving, Picture, picture_key};
use anyhow::Result;
use matrix_sdk::{Client, media::{MediaFormat, MediaRequestParameters, MediaThumbnailSettings}, ruma::{OwnedMxcUri, events::room::MediaSource}};
use std::sync::{Arc, LazyLock};
use tokio::sync::Semaphore;

/// How much decoded pictures may take, and what is left when that is too much.
const FULL: usize = 96 << 20;
const TRIMMED: usize = 64 << 20;
/// Decoding is the memory peak, so only a few run at once.
static SLOTS: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(4));

pub fn source(text: &str) -> Result<MediaSource> {
    if text.starts_with("mxc://") { Ok(MediaSource::Plain(OwnedMxcUri::from(text))) } else { Ok(serde_json::from_str(text)?) }
}

/// Forgets what wasn't looked at for the longest time.
fn trim(pictures: &mut std::collections::BTreeMap<String, Picture>) {
    let weight = |p: &Picture| if let Picture::Ready(f) = p { f.pixels.len() } else { 0 };
    let mut total: usize = pictures.values().map(weight).sum();
    if total <= FULL && pictures.len() < 5_000 { return; }
    let mut order: Vec<(u64, String, usize)> = pictures.iter().filter_map(|(k, p)| match p { Picture::Ready(f) => Some((f.used(), k.clone(), weight(p))), Picture::Failed(_) => Some((0, k.clone(), 0)), Picture::Loading => None }).collect();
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

/// Every step of an animated picture, or nothing if it doesn't move.
pub async fn moving(client: &Client, key: &str) -> Result<Option<Moving>> {
    let bytes = client.media().get_media_content(&MediaRequestParameters { source: source(key)?, format: MediaFormat::File }, true).await?;
    let _slot = SLOTS.acquire().await;
    tokio::task::spawn_blocking(move || steps(&bytes)).await?
}

fn steps(bytes: &[u8]) -> Result<Option<Moving>> {
    use image::{AnimationDecoder, ImageDecoder, ImageFormat, codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder}};
    /// All of them together, once decoded.
    const MOST: usize = 128 << 20;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(4_096), Some(4_096), Some(256 << 20));
    let data = std::io::Cursor::new(bytes);
    let frames = match image::guess_format(bytes)? {
        ImageFormat::Gif => { let mut d = GifDecoder::new(data)?; d.set_limits(limits)?; d.into_frames() }
        ImageFormat::WebP => { let mut d = WebPDecoder::new(data)?; d.set_limits(limits)?; if !d.has_animation() { return Ok(None); } d.into_frames() }
        ImageFormat::Png => { let d = PngDecoder::with_limits(data, limits)?; if !d.is_apng()? { return Ok(None); } d.apng()?.into_frames() }
        _ => return Ok(None),
    };
    let (mut out, mut total) = (Vec::new(), 0);
    for frame in frames {
        // What is there can be shown even if the end is missing.
        let Ok(frame) = frame else { break };
        let (above, below) = frame.delay().numer_denom_ms();
        let picture = image::DynamicImage::ImageRgba8(frame.into_buffer());
        let picture = if picture.width().max(picture.height()) > 800 { picture.thumbnail(800, 800) } else { picture }.into_rgba8();
        total += picture.len();
        if total > MOST { break; }
        // Browsers slow down pictures that claim to have no pause at all.
        let pause = above / below.max(1);
        let frame = Frame::new(out.len() as u64 + 1, picture.width(), picture.height(), picture.into_raw());
        out.push((if pause < 20 { 100 } else { pause }, Arc::new(frame)));
    }
    Ok((out.len() > 1).then(|| Arc::new(out)))
}

async fn fetch(client: &Client, key: &str, size: u32) -> Result<Frame> {
    let source = source(key)?;
    // Servers can't resize what they can't read.
    let format = if size > LARGE || matches!(source, MediaSource::Encrypted(_)) { MediaFormat::File } else { MediaFormat::Thumbnail(MediaThumbnailSettings::new(size.into(), size.into())) };
    let small = matches!(format, MediaFormat::Thumbnail(_));
    let get = async |format| {
        let bytes = client.media().get_media_content(&MediaRequestParameters { source: source.clone(), format }, true).await?;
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
    fn moving_pictures_keep_their_steps() {
        let mut gif = Vec::new();
        {
            let mut out = image::codecs::gif::GifEncoder::new(&mut gif);
            for shade in [10u8, 200, 90] { out.encode_frame(image::Frame::from_parts(image::RgbaImage::from_pixel(8, 6, image::Rgba([shade, 0, 0, 255])), 0, 0, image::Delay::from_numer_denom_ms(50, 1))).unwrap(); }
        }
        let found = steps(&gif).unwrap().unwrap();
        assert!(found.len() == 3 && found.iter().all(|(pause, f)| *pause == 50 && (f.width, f.height) == (8, 6)));
        gif.truncate(gif.len() / 2);
        let _ = steps(&gif);
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
        assert!(steps(png.get_ref()).unwrap().is_none() && steps(b"junk").is_err());
    }

    #[test]
    fn the_least_used_pictures_go_first() {
        let mut kept = std::collections::BTreeMap::new();
        for i in 0..20u64 { let frame = Frame::new(1, 1, 1, vec![0; 8 << 20]); frame.touch(i + 1); kept.insert(i.to_string(), Picture::Ready(Arc::new(frame))); }
        kept.insert("waiting".into(), Picture::Loading);
        trim(&mut kept);
        assert!(kept.len() == 9 && kept.contains_key("19") && kept.contains_key("12") && !kept.contains_key("11") && kept.contains_key("waiting"));
    }
}
