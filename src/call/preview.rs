//! What the own camera sees, before a call has begun.
use super::video::{self, Kind};
use crate::{model::Frame, settings::Settings};
use std::{sync::{Arc, atomic::{AtomicBool, Ordering}}, time::Duration};
use tokio::sync::{Mutex, oneshot};

/// The camera is on as long as this runs. Only one picture of it is taken at a time, as a camera can't be opened twice.
#[derive(Default)]
pub struct Preview { running: Option<(oneshot::Sender<()>, Arc<AtomicBool>)>, device: Arc<Mutex<()>> }

impl Preview {
    /// Hands over pictures, or why there are none. Never after [`Self::stop`], as long as `tell` looks at its first argument.
    pub fn start(&mut self, settings: &Settings, synthetic: bool, tell: impl Fn(&AtomicBool, Result<Arc<Frame>, String>) + Send + Sync + 'static) {
        self.stop();
        let (stop, mut stopped) = oneshot::channel();
        let (live, device, tell) = (Arc::new(AtomicBool::new(true)), self.device.clone(), Arc::new(tell));
        self.running = Some((stop, live.clone()));
        let (path, wishes, kind) = (settings.camera.clone(), settings.calls.clone(), if synthetic { Kind::Pattern } else { Kind::Camera });
        tokio::spawn(async move {
            let _device = device.lock().await;
            if !live.load(Ordering::Relaxed) { return; }
            let (seen, on) = (tell.clone(), live.clone());
            let capture = tokio::task::spawn_blocking(move || video::watch(kind, &path, &wishes, move |frame| seen(&on, Ok(Arc::new(frame))))).await;
            match capture.map_err(anyhow::Error::from).and_then(|c| c) {
                Ok(mut capture) => {
                    tokio::select! { _ = &mut stopped => {}, reason = capture.ended() => tell(&live, Err(reason)) }
                    capture.close().await;
                }
                Err(e) => tell(&live, Err(format!("{e:#}"))),
            }
        });
    }

    pub fn stop(&mut self) { if let Some((_, live)) = self.running.take() { live.store(false, Ordering::Relaxed); } }

    /// Stops, and waits until something else can use the camera.
    pub async fn release(&mut self) {
        self.stop();
        if tokio::time::timeout(Duration::from_secs(5), self.device.lock()).await.is_err() { tracing::warn!("the camera is still busy"); }
    }
}

impl Drop for Preview { fn drop(&mut self) { self.stop(); } }

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn shows_pictures_until_it_is_stopped() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut preview = Preview::default();
        let start = |preview: &mut Preview| { let tx = tx.clone(); preview.start(&Settings::default(), true, move |live, seen| if live.load(Ordering::Relaxed) { let _ = tx.send(seen); }) };
        start(&mut preview);
        let first = rx.recv().await.unwrap().unwrap();
        assert_eq!((first.width, first.height, first.pixels.len()), (320, 180, 320 * 180 * 4));
        let (red, blue) = (&first.pixels[..3], &first.pixels[319 * 4..][..3]);
        assert!(red[0] > 150 && red[2] < 100 && blue[2] > 100 && blue[0] < 100, "{red:?} {blue:?}");
        assert!(rx.recv().await.unwrap().unwrap().serial > first.serial);
        // Another camera takes over from the first.
        start(&mut preview);
        rx.recv().await.unwrap().unwrap();
        preview.release().await;
        while rx.try_recv().is_ok() {}
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(rx.try_recv().is_err());
    }
}
