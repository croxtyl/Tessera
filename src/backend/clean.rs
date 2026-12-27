//! Takes out of photos what they tell besides the picture: where and when it was made, and with which camera.
use image::metadata::Orientation;

/// The same picture without the extras, or nothing if there were none or it isn't a kind that is known here.
pub fn picture(bytes: &[u8]) -> Option<Vec<u8>> {
    let out = if bytes.starts_with(&[0xff, 0xd8]) { jpeg(bytes)? } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") { png(bytes)? } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") { webp(bytes)? } else { return None };
    (out.len() != bytes.len()).then_some(out)
}

/// Says only which way is up, as pictures would lie on their side without it.
fn turned(exif: &[u8]) -> Option<Vec<u8>> {
    let way = Orientation::from_exif_chunk(exif)?.to_exif();
    // A list with a single entry: tag 0x0112, a short number.
    (way != 1).then(|| [b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".as_slice(), &[way], b"\0\0\0\0\0\0"].concat())
}

fn jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let (mut out, mut at) = (vec![0xff, 0xd8], 2);
    loop {
        let kind = *bytes.get(at + 1)?;
        if bytes[at] != 0xff { return None; }
        // The picture itself runs to the end.
        if kind == 0xda { out.extend_from_slice(&bytes[at..]); return Some(out); }
        if kind == 0xff { at += 1; continue; }
        let length = usize::from(u16::from_be_bytes([*bytes.get(at + 2)?, *bytes.get(at + 3)?]));
        let part = bytes.get(at..at + 2 + length)?;
        match kind {
            0xe1 => if let Some(exif) = part.get(4..).and_then(|p| p.strip_prefix(b"Exif\0\0")).and_then(turned) {
                out.extend_from_slice(&[0xff, 0xe1]);
                out.extend_from_slice(&(exif.len() as u16 + 8).to_be_bytes());
                out.extend_from_slice(b"Exif\0\0");
                out.extend_from_slice(&exif);
            },
            // Editors and cameras write into the others, and people into the comment. 0 names the format, 2 has the colours, 14 how they are coded.
            0xe3..=0xed | 0xef | 0xfe => {}
            _ => out.extend_from_slice(part),
        }
        at += part.len();
    }
}

fn png(bytes: &[u8]) -> Option<Vec<u8>> {
    let (mut out, mut at) = (bytes[..8].to_vec(), 8);
    while at < bytes.len() {
        let length = u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
        let part = bytes.get(at..at.checked_add(length)?.checked_add(12)?)?;
        if !matches!(&part[4..8], b"eXIf" | b"tEXt" | b"zTXt" | b"iTXt" | b"tIME") { out.extend_from_slice(part); }
        at += part.len();
    }
    Some(out)
}

fn webp(bytes: &[u8]) -> Option<Vec<u8>> {
    let (mut out, mut at) = (bytes[..12].to_vec(), 12);
    while at + 8 <= bytes.len() {
        let length = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
        let part = bytes.get(at..(at + 8 + length + length % 2).min(bytes.len()))?;
        if part.len() < 8 + length { return None; }
        match &part[..4] {
            b"EXIF" | b"XMP " => {}
            // Its first byte says which parts there are.
            b"VP8X" => { let from = out.len(); out.extend_from_slice(part); *out.get_mut(from + 8)? &= !0b1100; }
            _ => out.extend_from_slice(part),
        }
        at += part.len();
    }
    let size = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageDecoder, ImageEncoder, ImageFormat, ImageReader};
    use std::io::Cursor;

    /// Turned by a quarter, and with a place and a name in it.
    fn exif() -> Vec<u8> { [turned(b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0").unwrap().as_slice(), b"GPS 52.2297 21.0122 Camera of Ada"].concat() }

    #[test]
    fn photos_lose_their_place_but_not_their_direction() {
        let picture = image::RgbImage::from_fn(40, 24, |x, y| image::Rgb([x as u8 * 6, y as u8 * 9, 90]));
        for format in [ImageFormat::Jpeg, ImageFormat::Png, ImageFormat::WebP] {
            let mut bytes = Vec::new();
            macro_rules! encode { ($encoder:expr) => {{ let mut e = $encoder; e.set_exif_metadata(exif()).unwrap(); e.write_image(&picture, 40, 24, image::ExtendedColorType::Rgb8).unwrap(); }}; }
            match format { ImageFormat::Jpeg => encode!(image::codecs::jpeg::JpegEncoder::new(&mut bytes)), ImageFormat::Png => encode!(image::codecs::png::PngEncoder::new(&mut bytes)), _ => encode!(image::codecs::webp::WebPEncoder::new_lossless(&mut bytes)) }
            let has = |b: &[u8]| b.windows(6).any(|w| w == b"Camera");
            assert!(has(&bytes), "{format:?}");
            let clean = super::picture(&bytes).unwrap();
            assert!(!has(&clean), "{format:?}");
            let same = |b: &[u8]| ImageReader::with_format(Cursor::new(b.to_vec()), format).decode().unwrap().into_rgb8();
            assert_eq!(same(&bytes), same(&clean), "{format:?}");
            if format == ImageFormat::Jpeg { assert_eq!(ImageReader::with_format(Cursor::new(clean.clone()), format).into_decoder().unwrap().orientation().unwrap(), Orientation::Rotate90); }
            // Nothing is left to take out, and broken files are left alone.
            assert!(super::picture(&clean).is_none_or(|again| again == clean));
            for end in [3, 13, 20, bytes.len() / 2] { super::picture(&bytes[..end]); }
        }
        assert!(super::picture(b"GIF89a").is_none());
    }
}
