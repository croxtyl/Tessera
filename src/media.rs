//! Playing sounds and videos, and recording voice messages. Decoding is left
//! to a separate ffmpeg process, so a hostile file can't reach this one.
use crate::{desktop::program, model::{Frame, Playback, Recording}};
use anyhow::{Context, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    collections::VecDeque, io::{Read, Write}, path::{Path, PathBuf}, process::{Child, Stdio},
    sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}, mpsc}, thread, time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Probe { pub length_ms: u64, pub width: u32, pub height: u32, pub sound: bool }

/// Media may only come from the file it was given, never from the network.
const GUARD: [&str; 5] = ["-v", "error", "-protocol_whitelist", "file,pipe", "-nostdin"];

#[cfg(target_os = "linux")]
static CAGED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    let fine = std::process::Command::new("bwrap").args(CAGE).args(["--", "ffprobe", "-version"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    if !fine { tracing::info!("bubblewrap isn't available, so media is decoded without a cage"); }
    fine
});

/// Decoders read files from strangers. Where bubblewrap works they run without network and see none of the user's files.
fn guarded(name: &str, file: &Path) -> std::process::Command {
    #[cfg(target_os = "linux")] {
        if *CAGED {
            let mut caged = program("bwrap");
            caged.args(CAGE).arg("--ro-bind").arg(file).arg(file).args(["--", name]);
            return caged;
        }
    }
    let _ = file;
    program(name)
}

/// A program that gets no network and sees no files besides its own and the system's.
pub fn caged(path: &Path) -> std::process::Command {
    #[cfg(target_os = "linux")]
    if *CAGED {
        let mut inside = program("bwrap");
        inside.args(CAGE).arg("--ro-bind").arg(path).arg(path).arg("--").arg(path);
        return inside;
    }
    program(path)
}

/// The system's programs, and nothing that belongs to the user.
#[cfg(target_os = "linux")]
const CAGE: [&str; 24] = ["--unshare-all", "--die-with-parent", "--new-session", "--clearenv", "--setenv", "PATH", "/usr/local/bin:/usr/bin:/bin", "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp", "--tmpfs", "/run", "--tmpfs", "/home", "--tmpfs", "/root", "--cap-drop", "ALL"];

pub async fn probe(path: &Path) -> Result<Probe> {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || inspect(&path)).await?
}

fn inspect(path: &Path) -> Result<Probe> {
    let out = guarded("ffprobe", path).args(&GUARD[..4]).args(["-show_entries", "format=duration:stream=codec_type,width,height", "-of", "json"]).arg(path).stdin(Stdio::null()).output().context("install ffmpeg to play this")?;
    if !out.status.success() { bail!("this file can't be played"); }
    let data: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let mut found = Probe { length_ms: data["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).map_or(0, |d| (d * 1000.0) as u64), ..Probe::default() };
    for stream in data["streams"].as_array().into_iter().flatten() {
        match stream["codec_type"].as_str() {
            Some("audio") => found.sound = true,
            Some("video") if found.width == 0 => { (found.width, found.height) = (stream["width"].as_u64().unwrap_or(0) as u32, stream["height"].as_u64().unwrap_or(0) as u32); }
            _ => {}
        }
    }
    Ok(found)
}

/// A decoder which goes away with whoever reads from it.
struct Decoder(Child);
impl Drop for Decoder { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }

fn decode(path: &Path, from_ms: u64, rest: &[String]) -> Result<Decoder> {
    Ok(Decoder(guarded("ffmpeg", path).args(GUARD).args(["-ss", &format!("{:.3}", from_ms as f64 / 1000.0), "-i"]).arg(path).args(rest)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().context("install ffmpeg to play this")?))
}

pub enum Order { Pause(bool), Seek(u64), Speed(f32), Stop }

/// Playing stops when this is dropped.
pub struct Player(mpsc::Sender<Order>);
impl Player { pub fn send(&self, order: Order) { let _ = self.0.send(order); } }

pub type Show = Arc<dyn Fn(Option<Playback>, Option<String>) + Send + Sync>;

/// Deletes the decrypted copy when playback is over.
struct Copy(PathBuf);
impl Drop for Copy { fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); } }

/// `silent` plays without a sound device, for tests.
pub fn play(path: PathBuf, source: String, silent: bool, show: Show) -> Player {
    let (tx, rx) = mpsc::channel();
    let spawned = thread::Builder::new().name("player".into()).spawn({ let show = show.clone(); move || {
        let copy = Copy(path);
        let error = run(&copy.0, source, silent, &rx, &show).err().map(|e| format!("{e:#}"));
        show(None, error);
    }});
    if let Err(e) = spawned { show(None, Some(format!("couldn't start playing: {e}"))); }
    Player(tx)
}

/// One uninterrupted stretch between seeks.
struct Stretch { played: Arc<AtomicU64>, ended: Arc<AtomicBool>, paused: Arc<AtomicBool>, stop: Arc<AtomicBool>, stream: Option<cpal::Stream>, rate: u64 }
impl Drop for Stretch { fn drop(&mut self) { self.stop.store(true, Ordering::Relaxed); } }

fn sound(path: &Path, from_ms: u64, speed: f32) -> Result<Stretch> {
    let device = cpal::default_host().default_output_device().context("there is no sound output")?;
    let mut config = device.default_output_config()?.config();
    config.channels = config.channels.min(2);
    let (channels, rate) = (usize::from(config.channels), u64::from(config.sample_rate));
    let mut decoder = decode(path, from_ms, &["-vn", "-af", &format!("atempo={speed}"), "-f", "f32le", "-ac", &channels.to_string(), "-ar", &rate.to_string(), "pipe:1"].map(str::to_owned))?;
    let mut input = decoder.0.stdout.take().context("no output")?;
    let buffer = Arc::new(Mutex::new(VecDeque::<f32>::new()));
    let new = || Arc::new(AtomicBool::new(false));
    let mut stretch = Stretch { played: Arc::default(), ended: new(), paused: new(), stop: new(), stream: None, rate };
    let (feed, stop, finished) = (buffer.clone(), stretch.stop.clone(), new());
    let last = finished.clone();
    thread::spawn(move || {
        let _decoder = decoder;
        let mut chunk = [0u8; 16 * 1024];
        let mut kept = 0;
        while !stop.load(Ordering::Relaxed) {
            // About a second ahead is plenty.
            if feed.lock().unwrap().len() > rate as usize * channels { thread::sleep(Duration::from_millis(50)); continue; }
            let Ok(read @ 1..) = input.read(&mut chunk[kept..]) else { break };
            let whole = (kept + read) / 4 * 4;
            feed.lock().unwrap().extend(chunk[..whole].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)));
            chunk.copy_within(whole..kept + read, 0);
            kept = kept + read - whole;
        }
        last.store(true, Ordering::Relaxed);
    });
    let (played, ended, paused) = (stretch.played.clone(), stretch.ended.clone(), stretch.paused.clone());
    let stream = device.build_output_stream(config, move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
        out.fill(0.0);
        if paused.load(Ordering::Relaxed) { return; }
        let mut buffer = buffer.lock().unwrap();
        let count = buffer.len().min(out.len());
        for (to, from) in out.iter_mut().zip(buffer.drain(..count)) { *to = from; }
        played.fetch_add((count / channels) as u64, Ordering::Relaxed);
        if count == 0 && finished.load(Ordering::Relaxed) { ended.store(true, Ordering::Relaxed); }
    }, |e| tracing::warn!("sound output failed: {e}"), None)?;
    stream.play()?;
    stretch.stream = Some(stream);
    Ok(stretch)
}

fn pictures(path: &Path, from_ms: u64, info: Probe) -> Result<(Decoder, u32, u32)> {
    let scale = (960.0 / f64::from(info.width.max(info.height))).min(1.0);
    let even = |v: u32| ((f64::from(v) * scale) as u32).max(2) & !1;
    let (width, height) = (even(info.width), even(info.height));
    let decoder = decode(path, from_ms, &["-an", "-vf", &format!("fps={FPS},scale={width}:{height}"), "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"].map(str::to_owned))?;
    Ok((decoder, width, height))
}

const FPS: u64 = 25;

fn run(path: &Path, source: String, silent: bool, orders: &mpsc::Receiver<Order>, show: &Show) -> Result<()> {
    let info = inspect(path)?;
    let mut now = Playback { source, length_ms: info.length_ms, speed: 1.0, ..Playback::default() };
    'stretch: loop {
        let start = now.at_ms;
        let audio = if info.sound && !silent { Some(sound(path, start, now.speed)?) } else { None };
        if let Some(a) = &audio { a.paused.store(now.paused, Ordering::Relaxed); }
        let mut video = if info.width > 0 { Some(pictures(path, start, info)?) } else { None };
        let (mut shown, mut clock, mut wall) = (0u64, 0.0f64, Instant::now());
        show(Some(now.clone()), None);
        let mut told = Instant::now();
        loop {
            while let Ok(order) = orders.try_recv() {
                match order {
                    Order::Pause(on) => { now.paused = on; if let Some(a) = &audio { a.paused.store(on, Ordering::Relaxed); } show(Some(now.clone()), None); }
                    Order::Seek(to) => { now.at_ms = to.min(info.length_ms); continue 'stretch; }
                    Order::Speed(speed) => { now.speed = speed.clamp(0.5, 2.0); continue 'stretch; }
                    Order::Stop => return Ok(()),
                }
            }
            if let Err(mpsc::TryRecvError::Disconnected) = orders.try_recv() { return Ok(()); }
            // Sound sets the pace when there is some; otherwise the wall clock.
            let passed = wall.elapsed().as_secs_f64();
            wall = Instant::now();
            if !now.paused { clock += passed; }
            if let Some(a) = &audio { clock = a.played.load(Ordering::Relaxed) as f64 / a.rate as f64; }
            now.at_ms = start + (clock * 1000.0 * f64::from(now.speed)) as u64;
            let mut fresh = false;
            if let Some((decoder, width, height)) = &mut video {
                let due = (now.at_ms - start) * FPS / 1000 + 1;
                while shown < due {
                    let mut pixels = vec![0; (*width * *height * 4) as usize];
                    let output = decoder.0.stdout.as_mut().context("no output")?;
                    if output.read_exact(&mut pixels).is_err() { video = None; break; }
                    shown += 1;
                    if shown == due { now.frame = Some(Arc::new(Frame::new(start * 1000 + shown, *width, *height, pixels))); fresh = true; }
                }
            }
            let over = match &audio { Some(a) => a.ended.load(Ordering::Relaxed) && video.is_none(), None => video.is_none() && now.at_ms >= info.length_ms };
            if over { return Ok(()); }
            if fresh || told.elapsed() > Duration::from_millis(200) { told = Instant::now(); show(Some(now.clone()), None); }
            thread::sleep(Duration::from_millis(if now.paused { 60 } else { 12 }));
        }
    }
}

/// Its length in milliseconds and its loudness over time.
type Recorded = Result<(u64, Vec<f32>)>;

/// A recording in progress; dropping it throws it away.
pub struct Recorder { path: PathBuf, stop: Option<mpsc::Sender<bool>>, done: Option<thread::JoinHandle<Recorded>> }

pub type Level = Arc<dyn Fn(Recording) + Send + Sync>;

/// `silent` records a generated tone instead of the microphone, for tests.
pub fn record(path: PathBuf, started_ms: u64, silent: bool, level: Level) -> Result<Recorder> {
    let (stop, stopped) = mpsc::channel::<bool>();
    let (ready, begun) = mpsc::channel();
    let to = path.clone();
    let done = thread::Builder::new().name("recorder".into()).spawn(move || {
        let (tx, samples) = mpsc::channel::<Vec<f32>>();
        let opened = if silent { Ok((None, 48_000, 1)) } else { microphone(tx.clone()) };
        let (mut stream, rate, channels) = match opened { Ok(o) => o, Err(e) => { let _ = ready.send(Err(e)); return Ok((0, Vec::new())); } };
        let child = program("ffmpeg").args(["-v", "error", "-y", "-f", "f32le", "-ar", &rate.to_string(), "-ac", &channels.to_string(), "-i", "pipe:0", "-c:a", "libopus", "-b:a", "32k", "-ac", "1", "-application", "voip", "-f", "ogg"])
            .arg(&to).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        let mut encoder = match child { Ok(c) => Decoder(c), Err(_) => { let _ = ready.send(Err(anyhow::anyhow!("install ffmpeg to record voice messages"))); return Ok((0, Vec::new())); } };
        let _ = ready.send(Ok(()));
        let mut input = encoder.0.stdin.take().context("no input")?;
        // Apart from the recording, so that an encoder that is slow to start doesn't delay its end.
        let (write, written) = mpsc::channel::<Vec<u8>>();
        let writer = thread::Builder::new().name("recording".into()).spawn(move || written.iter().try_for_each(|bytes| input.write_all(&bytes)))?;
        let (mut levels, mut count, mut peak, mut part) = (Vec::new(), 0u64, 0.0f32, 0u64);
        let tone = Instant::now();
        loop {
            let last = match stopped.try_recv() {
                Ok(true) => true,
                Ok(false) | Err(mpsc::TryRecvError::Disconnected) => return Ok((0, Vec::new())),
                Err(mpsc::TryRecvError::Empty) => false,
            };
            if silent {
                thread::sleep(Duration::from_millis(20));
                let due = (tone.elapsed().as_secs_f64() * 48_000.0) as u64;
                let wave: Vec<f32> = (count..due).map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.4).collect();
                // In small pieces, as a microphone does.
                for piece in wave.chunks(960) { let _ = tx.send(piece.to_vec()); }
            }
            // Sound that waits here at the end still belongs to the recording.
            let next = if last { drop(stream.take()); None } else { samples.recv_timeout(Duration::from_millis(100)).ok() };
            for data in next.into_iter().chain(samples.try_iter()) {
                let bytes: Vec<u8> = data.iter().flat_map(|s| s.to_le_bytes()).collect();
                write.send(bytes).context("the recording couldn't be saved")?;
                let frames = (data.len() / channels) as u64;
                (count, part) = (count + frames, part + frames);
                peak = data.iter().fold(peak, |p, s| p.max(s.abs()));
                if part >= rate / 10 { levels.push(peak.min(1.0)); (peak, part) = (0.0, 0); level(Recording { started_ms, levels: levels.clone() }); }
            }
            if last { break; }
        }
        drop(write);
        writer.join().map_err(|_| anyhow::anyhow!("recording failed"))??;
        anyhow::ensure!(encoder.0.wait()?.success(), "the recording couldn't be saved");
        Ok((count * 1000 / rate, outline(&levels)))
    })?;
    begun.recv().context("recording didn't start")??;
    Ok(Recorder { path, stop: Some(stop), done: Some(done) })
}

impl Recorder {
    /// The finished file, its length, and its outline.
    pub fn finish(mut self) -> Result<(PathBuf, u64, Vec<f32>)> {
        if let Some(stop) = self.stop.take() { let _ = stop.send(true); }
        let (length, levels) = self.done.take().context("already finished")?.join().map_err(|_| anyhow::anyhow!("recording failed"))??;
        let path = std::mem::take(&mut self.path);
        Ok((path, length, levels))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(done) = self.done.take() { let _ = done.join(); }
        if !self.path.as_os_str().is_empty() { let _ = std::fs::remove_file(&self.path); }
    }
}

fn microphone(tx: mpsc::Sender<Vec<f32>>) -> Result<(Option<cpal::Stream>, u64, usize)> {
    let device = cpal::default_host().default_input_device().context("no microphone was found")?;
    let config = device.default_input_config()?.config();
    let (rate, channels) = (u64::from(config.sample_rate), usize::from(config.channels));
    let stream = device.build_input_stream(config, move |data: &[f32], _: &cpal::InputCallbackInfo| { let _ = tx.send(data.to_vec()); }, |e| tracing::warn!("microphone failed: {e}"), None)?;
    stream.play()?;
    Ok((Some(stream), rate, channels))
}

/// At most a hundred values, as messages carry the outline with them.
fn outline(levels: &[f32]) -> Vec<f32> {
    if levels.len() <= 100 { return levels.to_vec(); }
    (0..100).map(|i| levels[i * levels.len() / 100..((i + 1) * levels.len() / 100).max(i * levels.len() / 100 + 1)].iter().fold(0.0, |a: f32, b| a.max(*b))).collect()
}

/// Short sounds of a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chime { Joined, Left, Hand, Reaction }

impl Chime {
    /// Notes in hertz, each with its length in milliseconds.
    fn notes(self) -> &'static [(f32, u32)] {
        match self { Self::Joined => &[(523.3, 90), (784.0, 160)], Self::Left => &[(784.0, 90), (523.3, 160)], Self::Hand => &[(659.3, 80), (659.3, 80), (987.8, 160)], Self::Reaction => &[(1046.5, 70), (1318.5, 110)] }
    }

    /// Soft tones that fade out, so that nothing clicks.
    fn samples(self, rate: u32, percent: u32) -> Vec<f32> {
        let loud = percent.min(100) as f32 / 100.0 * 0.35;
        self.notes().iter().flat_map(|(hertz, ms)| {
            let count = rate * ms / 1000;
            (0..count).map(move |i| {
                let (at, along) = (i as f32 / rate as f32, i as f32 / count as f32);
                let wave = (std::f32::consts::TAU * hertz * at).sin() + 0.25 * (2.0 * std::f32::consts::TAU * hertz * at).sin();
                wave * loud * (along * 20.0).min(1.0) * (1.0 - along).powi(2)
            })
        }).collect()
    }
}

/// Plays a short sound beside everything else. Without a sound device nothing happens.
pub fn chime(chime: Chime, percent: u32) {
    if percent == 0 { return; }
    let play = move || -> Result<()> {
        let device = cpal::default_host().default_output_device().context("there is no sound output")?;
        let config = device.default_output_config()?.config();
        let channels = usize::from(config.channels);
        let mut samples = chime.samples(config.sample_rate, percent).into_iter();
        let long = Duration::from_millis(chime.notes().iter().map(|n| u64::from(n.1)).sum::<u64>() + 250);
        let stream = device.build_output_stream(config, move |out: &mut [f32], _: &cpal::OutputCallbackInfo| for frame in out.chunks_mut(channels) { frame.fill(samples.next().unwrap_or(0.0)); }, |e| tracing::info!("no chime: {e}"), None)?;
        stream.play()?;
        thread::sleep(long);
        Ok(())
    };
    let _ = thread::Builder::new().name("chime".into()).spawn(move || if let Err(e) = play() { tracing::info!("no chime: {e:#}"); });
}

/// Reads a picture. Refuses absurd dimensions, which a tiny hostile file can claim.
pub fn read_picture(bytes: &[u8]) -> Result<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(12_000), Some(12_000), Some(256 << 20));
    reader.limits(limits);
    reader.decode().context("not a picture")
}

pub fn open_picture(path: &str) -> Result<image::DynamicImage> { read_picture(&std::fs::read(path)?) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_sound_plays_back() {
        let path = std::env::temp_dir().join(format!("tessera-record-{}.ogg", std::process::id()));
        let heard = Arc::new(Mutex::new(0));
        let meter = heard.clone();
        let recorder = record(path.clone(), 0, true, Arc::new(move |r| *meter.lock().unwrap() = r.levels.len())).unwrap();
        thread::sleep(Duration::from_millis(1300));
        let (file, length, levels) = recorder.finish().unwrap();
        assert!((1000..2000).contains(&length) && levels.iter().all(|l| (0.3..=0.5).contains(l)) && *heard.lock().unwrap() >= 5, "{length} {levels:?}");
        let info = inspect(&file).unwrap();
        assert!(info.sound && info.width == 0 && info.length_ms.abs_diff(length) < 200, "{info:?}");

        let seen = Arc::new(Mutex::new((Vec::new(), None)));
        let log = seen.clone();
        let player = play(file.clone(), "x".into(), true, Arc::new(move |p, e| { let mut l = log.lock().unwrap(); match p { Some(p) => l.0.push(p.at_ms), None => l.1 = Some(e) } }));
        player.send(Order::Seek(500));
        let begun = Instant::now();
        while seen.lock().unwrap().1.is_none() && begun.elapsed().as_secs() < 10 { thread::sleep(Duration::from_millis(20)); }
        let (at, end) = &*seen.lock().unwrap();
        assert_eq!(end, &Some(None));
        assert!(at.windows(2).all(|w| w[0] <= w[1]) && at.contains(&500), "{at:?}");
        assert!(!file.exists(), "the decrypted copy is removed");
    }

    #[test]
    fn videos_show_pictures_in_order() {
        let path = std::env::temp_dir().join(format!("tessera-video-{}.mkv", std::process::id()));
        assert!(program("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=320x180:rate=25:duration=1", "-c:v", "mpeg4"]).arg(&path).status().unwrap().success());
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let _player = play(path, "x".into(), true, Arc::new(move |p, e| { let _ = tx.lock().unwrap().send((p, e)); }));
        let mut serials = Vec::new();
        while let Ok((Some(p), _)) = rx.recv_timeout(Duration::from_secs(10)) { if let Some(f) = p.frame { assert_eq!((f.width, f.height, f.pixels.len()), (320, 180, 320 * 180 * 4)); serials.push(f.serial); } }
        serials.dedup();
        assert!(serials.len() > 10 && serials.is_sorted(), "{serials:?}");
    }

    #[test]
    fn long_outlines_are_shortened() {
        let levels: Vec<f32> = (0..1234).map(|i| i as f32 / 1234.0).collect();
        assert_eq!(outline(&levels).len(), 100);
        assert_eq!(outline(&[0.5]), [0.5]);
    }
}
