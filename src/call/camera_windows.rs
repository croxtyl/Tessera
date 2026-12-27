//! Cameras through Media Foundation.
use super::{Sink, from_nv12, from_yuyv, push_jpeg};
use anyhow::{Context, Result, bail};
use nokhwa::{Camera, query, utils::{ApiBackend, CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType, Resolution}};
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether this edition of Windows has the libraries. Without them, using any of this ends the app.
fn supported() -> bool {
    use windows_sys::{Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW}, w};
    [w!("mf.dll"), w!("mfplat.dll"), w!("mfreadwrite.dll")].into_iter().all(|name| unsafe { !LoadLibraryExW(name, std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32).is_null() })
}

/// What Windows calls the cameras, and their names.
pub fn cameras() -> Vec<(String, String)> {
    if !supported() { return Vec::new(); }
    query(ApiBackend::MediaFoundation).unwrap_or_default().into_iter().map(|c| (c.index().as_string(), c.human_name())).collect()
}

pub(super) fn camera(sink: &mut Sink, wanted: &str, height: u32, stop: &AtomicBool) -> Result<()> {
    if !supported() { bail!("this edition of Windows can't use cameras"); }
    let index = if wanted.is_empty() { query(ApiBackend::MediaFoundation)?.first().context("no camera was found")?.index().clone() } else { wanted.parse().map_or_else(|_| CameraIndex::String(wanted.into()), CameraIndex::Index) };
    let best = RequestedFormatType::Closest(CameraFormat::new(Resolution::new(height * 16 / 9, height), FrameFormat::MJPEG, 30));
    let mut camera = Camera::with_backend(index, RequestedFormat::with_formats(best, &[FrameFormat::MJPEG, FrameFormat::YUYV, FrameFormat::NV12]), ApiBackend::MediaFoundation).context("no usable camera was found")?;
    camera.open_stream()?;
    while !stop.load(Ordering::Relaxed) {
        let frame = camera.frame()?;
        let (data, width, height) = (frame.buffer(), frame.resolution().width(), frame.resolution().height());
        let buffer = match frame.source_frame_format() {
            FrameFormat::MJPEG => { push_jpeg(sink, data); continue; }
            FrameFormat::YUYV => from_yuyv(data, width as usize, height as usize, width as usize * 2),
            _ => from_nv12(data, width as usize, height as usize),
        };
        if let Some(buffer) = buffer { sink.push(buffer, width, height); }
    }
    let _ = camera.stop_stream();
    Ok(())
}
