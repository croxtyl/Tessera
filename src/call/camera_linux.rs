//! Cameras through Video4Linux.
use super::{Sink, from_yuyv, push_jpeg};
use anyhow::{Context, Result};
use std::sync::atomic::{AtomicBool, Ordering};

/// Paths and names of the cameras. One camera often has several devices, of
/// which only some deliver pictures.
pub fn cameras() -> Vec<(String, String)> {
    use v4l::video::Capture as _;
    let mut found: Vec<(usize, String, String)> = v4l::context::enum_devices().into_iter().filter_map(|node| {
        let formats = v4l::Device::with_path(node.path()).ok()?.enum_formats().ok()?;
        let usable = formats.iter().any(|f| matches!(&f.fourcc.repr, b"MJPG" | b"YUYV"));
        usable.then(|| (node.index(), node.path().to_string_lossy().into_owned(), node.name().unwrap_or_else(|| "Camera".into())))
    }).collect();
    found.sort();
    found.into_iter().map(|(_, path, name)| (path, name)).collect()
}

pub(super) fn camera(sink: &mut Sink, path: &str, height: u32, stop: &AtomicBool) -> Result<()> {
    use v4l::{FourCC, buffer::Type, io::traits::CaptureStream, video::Capture as _};
    // Virtual and metadata devices show up too; take the first that delivers.
    let (device, format) = v4l::context::enum_devices().into_iter().filter(|node| path.is_empty() || node.path().to_string_lossy() == path).filter_map(|node| {
        let device = v4l::Device::with_path(node.path()).ok()?;
        let mut wanted = device.format().ok()?;
        (wanted.width, wanted.height) = (height * 16 / 9, height);
        [b"MJPG", b"YUYV"].into_iter().find_map(|code| {
            wanted.fourcc = FourCC::new(code);
            device.set_format(&wanted).ok().filter(|f| f.fourcc.repr == *code)
        }).map(|format| (device, format))
    }).next().context("no usable camera was found")?;
    let mut stream = v4l::io::mmap::Stream::with_buffers(&device, Type::VideoCapture, 4)?;
    while !stop.load(Ordering::Relaxed) {
        let (data, meta) = stream.next()?;
        let data = &data[..(meta.bytesused as usize).min(data.len())];
        let (width, height) = (format.width, format.height);
        if format.fourcc.repr == *b"YUYV" {
            if let Some(buffer) = from_yuyv(data, width as usize, height as usize, format.stride as usize) { sink.push(buffer, width, height); }
        } else { push_jpeg(sink, data); }
    }
    Ok(())
}
