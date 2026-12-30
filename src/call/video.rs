//! Turns a camera or a shared screen into frames for the call.
use tessera_backdrop::{Backdrop, Planes};
use crate::{model::{Frame, now_ms}, settings::Calls};
use anyhow::{Context, Result, bail};
use livekit::webrtc::{
    native::yuv_helper, desktop_capturer::{DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions},
    video_frame::{I420Buffer, VideoFrame, VideoRotation},
    video_source::{VideoResolution, native::NativeVideoSource},
};
use std::{sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc}, thread, time::{Duration, Instant}};
use tokio::{sync::oneshot, task::JoinHandle};

#[cfg(not(windows))] #[path = "camera_linux.rs"] mod system;
#[cfg(windows)] #[path = "camera_windows.rs"] mod system;
pub use system::cameras;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Camera, Screen, /** A generated picture, for tests. */ Pattern }

/// Capturing stops, and the device is released, when this is dropped.
pub struct Capture { pub source: NativeVideoSource, stop: Arc<AtomicBool>, over: Option<oneshot::Receiver<String>>, watch: Option<JoinHandle<()>> }

impl Capture {
    /// Waits until it ends by itself, and says why.
    pub async fn ended(&mut self) -> String {
        let Some(over) = &mut self.over else { return std::future::pending().await };
        let reason = over.await;
        self.over = None;
        reason.unwrap_or_default()
    }

    /// Stops, and waits until the device can be used again.
    pub async fn close(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(over) = self.over.take() { let _ = tokio::time::timeout(Duration::from_secs(3), over).await; }
    }

    /// Says so if it ends by itself: the camera was pulled out, or the desktop stopped sharing.
    pub fn when_over(&mut self, tell: impl FnOnce(String) + Send + 'static) {
        let Some(over) = self.over.take() else { return };
        self.watch = Some(tokio::spawn(async move { if let Ok(reason) = over.await { tell(reason); } }));
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // Nobody needs to hear of an end that was asked for.
        if let Some(watch) = &self.watch { watch.abort(); }
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Blocks until the first picture arrives, which for a shared screen includes
/// the time the user takes to choose one. Has to be called from the async
/// runtime, which the video source uses to repeat still pictures.
/// `path` is one of [`cameras`] or [`screens`], or empty for any.
pub fn start(kind: Kind, path: &str, wishes: &Calls) -> Result<Capture> { begin(kind, path, wishes, None) }

/// As [`start`], for looking at the pictures here. There are fewer of them, and they are no larger than needed.
pub fn watch(kind: Kind, path: &str, wishes: &Calls, tell: impl FnMut(Frame) + Send + 'static) -> Result<Capture> { begin(kind, path, wishes, Some(Tap { tell: Box::new(tell), last: None })) }

fn begin(kind: Kind, path: &str, wishes: &Calls, tap: Option<Tap>) -> Result<Capture> {
    // A background that can't be shown must not mean that everyone sees the room instead.
    let backdrop = if kind == Kind::Screen { None } else { Backdrop::new(&wishes.background, crate::media::open_picture)? };
    let quality = if kind == Kind::Screen { &wishes.screen } else { &wishes.camera };
    let (height, fps) = (if quality.height == 0 { 720 } else { quality.height.clamp(180, 2160) }, if quality.fps == 0 { 15 } else { quality.fps.clamp(1, 60) });
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::sync_channel(1);
    let (end, over) = oneshot::channel();
    let mut sink = Sink { first: Some(tx), source: None, screen: kind == Kind::Screen, backdrop, tap };
    let (flag, runtime, path) = (stop.clone(), tokio::runtime::Handle::current(), path.to_owned());
    thread::Builder::new().name("capture".into()).spawn(move || {
        let _runtime = runtime.enter();
        let result = match kind {
            Kind::Camera => system::camera(&mut sink, &path, height, &flag),
            Kind::Pattern => pattern(&mut sink, &flag),
            Kind::Screen => {
                // The capturer takes the sink with it, so keep a way to report.
                let first = sink.first.clone();
                if let (Err(e), Some(tx)) = (screen(sink, &path, fps, &flag), first) { let _ = end.send(format!("{e:#}")); let _ = tx.try_send(Err(e)); }
                return;
            }
        };
        if let Err(e) = result {
            match sink.first.take() {
                Some(tx) => { let _ = tx.send(Err(e)); }
                None => { tracing::warn!("capture stopped: {e:#}"); let _ = end.send(format!("{e:#}")); }
            }
        }
    })?;
    // From here on dropping the guard also stops a capture nobody waits for.
    let guard = Stop(Some(stop));
    let source = rx.recv_timeout(Duration::from_secs(if kind == Kind::Screen { 120 } else { 10 })).context("no picture arrived")??;
    Ok(Capture { source, stop: guard.keep(), over: Some(over), watch: None })
}

struct Stop(Option<Arc<AtomicBool>>);
impl Stop { fn keep(mut self) -> Arc<AtomicBool> { self.0.take().expect("kept once") } }
impl Drop for Stop { fn drop(&mut self) { if let Some(s) = &self.0 { s.store(true, Ordering::Relaxed); } } }

struct Sink { first: Option<mpsc::SyncSender<Result<NativeVideoSource>>>, source: Option<NativeVideoSource>, screen: bool, backdrop: Option<Backdrop>, tap: Option<Tap> }

/// Takes pictures for the window rather than for a call.
struct Tap { tell: Box<dyn FnMut(Frame) + Send>, last: Option<Instant> }

impl Tap {
    const PAUSE: Duration = Duration::from_millis(60);
    const WIDTH: u32 = 960;
    fn due(&self) -> bool { self.last.is_none_or(|l| l.elapsed() >= Self::PAUSE) }
    fn show(&mut self, buffer: &mut I420Buffer, width: u32, height: u32) {
        self.last = Some(Instant::now());
        let small = (width > Self::WIDTH).then(|| (Self::WIDTH, (height * Self::WIDTH / width).max(2)));
        let scaled = small.map(|(w, h)| buffer.scale(w as i32, h as i32));
        let ((width, height), buffer) = (small.unwrap_or((width, height)), scaled.as_ref().unwrap_or(buffer));
        let ((y, u, v), (sy, su, sv)) = (buffer.data(), buffer.strides());
        let mut pixels = vec![0; (width * height * 4) as usize];
        // libyuv names formats by word, so ABGR is RGBA in memory.
        yuv_helper::i420_to_abgr(y, sy, u, su, v, sv, &mut pixels, width * 4, width as i32, height as i32);
        // Also grows from one camera to the next.
        (self.tell)(Frame::new(now_ms(), width, height, pixels));
    }
}

impl Sink {
    /// Whether anybody wants another picture already.
    fn due(&self) -> bool { self.tap.as_ref().is_none_or(Tap::due) }

    fn push(&mut self, mut buffer: I420Buffer, width: u32, height: u32) {
        if !self.due() { return; }
        if let Some(backdrop) = &mut self.backdrop {
            let (ys, us, vs) = buffer.strides();
            let (y, u, v) = buffer.data_mut();
            backdrop.apply(&mut Planes { width: width as usize, height: height as usize, y: (y, ys as usize), u: (u, us as usize), v: (v, vs as usize) });
        }
        if let Some(tap) = &mut self.tap { tap.show(&mut buffer, width, height); }
        let source = self.source.get_or_insert_with(|| NativeVideoSource::new(VideoResolution { width, height }, self.screen));
        source.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
        if let Some(tx) = self.first.take() { let _ = tx.send(Ok(source.clone())); }
    }
}

/// Screens and windows to choose from, as pairs of id and name. Empty where the desktop has a chooser of its own.
pub fn screens() -> Vec<(String, String)> {
    if !cfg!(windows) { return Vec::new(); }
    let list = |kind, letter: char| DesktopCapturer::new(DesktopCapturerOptions::new(kind)).map(|c| c.get_source_list()).unwrap_or_default().into_iter().map(move |s| (format!("{letter}{}", s.id()), s.title()));
    let screens = list(DesktopCaptureSourceType::Screen, 's').enumerate().map(|(i, (id, name))| (id, if name.is_empty() { crate::i18n::tf("Screen {}", &[&(i + 1).to_string()]) } else { name }));
    screens.chain(list(DesktopCaptureSourceType::Window, 'w').filter(|w| !w.1.is_empty())).collect()
}

fn screen(mut sink: Sink, chosen: &str, fps: u32, stop: &AtomicBool) -> Result<()> {
    // On Wayland the desktop shows its own chooser, so no list is needed.
    #[cfg(not(windows))] let kind = DesktopCaptureSourceType::Generic;
    #[cfg(windows)] let kind = if chosen.starts_with('w') { DesktopCaptureSourceType::Window } else { DesktopCaptureSourceType::Screen };
    let mut options = DesktopCapturerOptions::new(kind);
    options.set_include_cursor(true);
    let mut capturer = DesktopCapturer::new(options).context("screen sharing isn't available on this desktop")?;
    let refused = Arc::new(AtomicBool::new(false));
    let failed = refused.clone();
    // Windows has no chooser, so ours gives the id. Without one it's the first screen.
    let source = if cfg!(windows) {
        let list = capturer.get_source_list();
        if chosen.is_empty() { list.into_iter().next() } else { Some(list.into_iter().find(|s| s.id().to_string() == chosen[1..]).context("that window is gone")?) }
    } else { None };
    capturer.start_capture(source, move |frame| match frame {
        Ok(frame) => {
            let (width, height) = (frame.width().max(0) as usize & !1, frame.height().max(0) as usize & !1);
            if let Some(buffer) = from_rgba(frame.data(), width, height, frame.stride() as usize, Order::Bgra) { sink.push(buffer, width as u32, height as u32); }
        }
        Err(livekit::webrtc::desktop_capturer::CaptureError::Permanent) => failed.store(true, Ordering::Relaxed),
        Err(_) => {}
    });
    while !stop.load(Ordering::Relaxed) {
        let begun = Instant::now();
        capturer.capture_frame();
        if refused.load(Ordering::Relaxed) { bail!("screen sharing was refused or ended"); }
        thread::sleep(Duration::from_millis(1000 / u64::from(fps)).saturating_sub(begun.elapsed()));
    }
    Ok(())
}

/// One picture as cameras send them. Damaged ones are common right after a camera starts.
fn push_jpeg(sink: &mut Sink, data: &[u8]) {
    if !sink.due() { return; }
    let Ok(picture) = image::load_from_memory_with_format(data, image::ImageFormat::Jpeg) else { return };
    let rgba = picture.into_rgba8();
    let (width, height) = rgba.dimensions();
    if let Some(buffer) = from_rgba(rgba.as_raw(), width as usize, height as usize, width as usize * 4, Order::Rgba) { sink.push(buffer, width, height); }
}

fn pattern(sink: &mut Sink, stop: &AtomicBool) -> Result<()> {
    let (width, height) = (320usize, 180usize);
    for step in 0usize.. {
        if stop.load(Ordering::Relaxed) { break; }
        let pixels: Vec<u8> = (0..width * height).flat_map(|i| if i % width < width / 2 { [220, 30, 30, 255] } else { [30, 30, (150 + step % 100) as u8, 255] }).collect();
        sink.push(from_rgba(&pixels, width, height, width * 4, Order::Rgba).context("pattern")?, width as u32, height as u32);
        thread::sleep(Duration::from_millis(33));
    }
    Ok(())
}

/// How the four bytes of a pixel follow each other in memory.
#[derive(Clone, Copy)]
enum Order { Rgba, Bgra }

/// Returns `None` if the data is shorter than its dimensions claim.
fn from_rgba(data: &[u8], width: usize, height: usize, stride: usize, order: Order) -> Option<I420Buffer> {
    if width < 2 || height < 2 || stride < width * 4 || data.len() < stride * (height - 1) + width * 4 { return None; }
    let (w, h, stride) = (i32::try_from(width).ok()?, i32::try_from(height).ok()?, u32::try_from(stride).ok()?);
    // The last row may come without its padding, which the library insists on.
    let whole = stride as usize * height;
    let padded = (data.len() < whole).then(|| { let mut all = data.to_vec(); all.resize(whole, 0); all });
    let data = padded.as_deref().unwrap_or(data);
    let mut buffer = I420Buffer::new(width as u32, height as u32);
    let (sy, su, sv) = buffer.strides();
    let (ys, us, vs) = buffer.data_mut();
    // libyuv names formats by word, so the names are the reverse of what is in memory.
    let convert = match order { Order::Rgba => yuv_helper::abgr_to_i420, Order::Bgra => yuv_helper::argb_to_i420 };
    convert(data, stride, ys, sy, us, su, vs, sv, w, h);
    Some(buffer)
}

fn from_yuyv(data: &[u8], width: usize, height: usize, stride: usize) -> Option<I420Buffer> {
    let stride = stride.max(width * 2);
    if !width.is_multiple_of(2) || width == 0 || height == 0 || data.len() < stride * (height - 1) + width * 2 { return None; }
    let mut buffer = I420Buffer::new(width as u32, height as u32);
    let (sy, su, sv) = buffer.strides();
    let (ys, us, vs) = buffer.data_mut();
    for (y, row) in data.chunks(stride).take(height).enumerate() {
        for (x, pair) in row[..width * 2].as_chunks::<4>().0.iter().enumerate() {
            ys[y * sy as usize + x * 2] = pair[0];
            ys[y * sy as usize + x * 2 + 1] = pair[2];
            if y % 2 == 0 { us[y / 2 * su as usize + x] = pair[1]; vs[y / 2 * sv as usize + x] = pair[3]; }
        }
    }
    Some(buffer)
}

/// Brightness for every pixel, then both colours in turn for every four.
#[cfg(any(windows, test))]
fn from_nv12(data: &[u8], width: usize, height: usize) -> Option<I420Buffer> {
    if width < 2 || height < 2 || !width.is_multiple_of(2) || !height.is_multiple_of(2) || data.len() < width * height * 3 / 2 { return None; }
    let mut buffer = I420Buffer::new(width as u32, height as u32);
    let (sy, su, sv) = buffer.strides();
    let (ys, us, vs) = buffer.data_mut();
    let (light, colour) = data.split_at(width * height);
    for (y, row) in light.chunks(width).enumerate() { ys[y * sy as usize..][..width].copy_from_slice(row); }
    for (y, row) in colour.chunks(width).take(height / 2).enumerate() {
        for (x, pair) in row.as_chunks::<2>().0.iter().enumerate() { us[y * su as usize + x] = pair[0]; vs[y * sv as usize + x] = pair[1]; }
    }
    Some(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_convert_and_short_data_is_refused() {
        // Blue, green, red order, with padding at the end of each row.
        let mut data = vec![0u8; 24 * 4];
        for y in 0..4 { for x in 0..4 { data[y * 24 + x * 4 + 2] = 255; } }
        let red = from_rgba(&data, 4, 4, 24, Order::Bgra).unwrap();
        let (y, u, v) = red.data();
        // Implementations round differently by one.
        assert!(y[0].abs_diff(82) <= 1 && u[0].abs_diff(90) <= 1 && v[0].abs_diff(240) <= 1, "{:?}", (y[0], u[0], v[0]));
        assert!(from_rgba(&data[..80], 4, 4, 24, Order::Bgra).is_none());

        let camera = from_yuyv(&[10, 100, 20, 200, 30, 0, 40, 0], 2, 2, 4).unwrap();
        let (y, u, v) = camera.data();
        assert_eq!((y[0], y[1], u[0], v[0]), (10, 20, 100, 200));
        assert!(from_yuyv(&[0; 7], 2, 2, 4).is_none());

        let camera = from_nv12(&[1, 2, 3, 4, 100, 200], 2, 2).unwrap();
        let (y, u, v) = camera.data();
        assert_eq!((y[0], y[1], u[0], v[0]), (1, 2, 100, 200));
        assert!(from_nv12(&[0; 5], 2, 2).is_none());
    }
}
