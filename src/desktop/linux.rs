//! Linux: the tray and other launches are reached over D-Bus.
use super::{Asked, SHOWN, mark, place};
use anyhow::{Context, Result};
use std::{path::PathBuf, sync::atomic::{AtomicUsize, Ordering}};
use crate::model::Ask;

/// The icon next to the clock. `None` where the desktop has no place for it.
pub struct Tray(Option<ksni::Handle<Icon>>);

struct Icon { unread: bool, mentions: u64, asked: Asked }

impl ksni::Tray for Icon {
    fn id(&self) -> String { "tessera".into() }
    fn title(&self) -> String { "Tessera".into() }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let size = 48;
        // The format wants alpha first.
        let data = mark(size, self.unread, self.mentions > 0).as_chunks::<4>().0.iter().flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
        vec![ksni::Icon { width: size as i32, height: size as i32, data }]
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: if self.mentions > 0 { format!("Tessera ({})", self.mentions) } else { "Tessera".into() }, ..Default::default() }
    }
    fn activate(&mut self, _: i32, _: i32, _: Option<String>) { (self.asked)(Ask::Show); }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use crate::i18n::t;
        let item = |label: &str, ask: Ask| ksni::menu::StandardItem { label: label.into(), activate: Box::new(move |i: &mut Self, _| (i.asked)(ask.clone())), ..Default::default() }.into();
        vec![item(t("Open Tessera"), Ask::Show), item(t("Quit"), Ask::Quit)]
    }
}

impl Tray {
    pub async fn start(asked: Asked) -> Self {
        use ksni::TrayMethods;
        match (Icon { unread: false, mentions: 0, asked }).spawn().await {
            Ok(handle) => { SHOWN.store(true, Ordering::Relaxed); Self(Some(handle)) }
            Err(e) => { tracing::info!("no tray here: {e}"); Self(None) }
        }
    }

    /// Desktops may offer the place for it only after a while.
    pub fn missing(&self) -> bool { self.0.is_none() }

    /// Told whether the place for it is still there. It comes back by itself.
    pub fn visible(&self, on: bool) { SHOWN.store(on && self.0.is_some(), Ordering::Relaxed); }

    pub async fn show(&self, unread: bool, mentions: u64) {
        if let Some(handle) = &self.0 { handle.update(|i| { i.unread = unread; i.mentions = mentions; }).await; }
    }

    pub async fn stop(&mut self) {
        SHOWN.store(false, Ordering::Relaxed);
        if let Some(handle) = self.0.take() { handle.shutdown().await; }
    }
}

/// The number on the app's icon in docks which support it.
pub struct Badge(Option<zbus::Connection>);

impl Badge {
    pub async fn new() -> Self { Self(zbus::Connection::session().await.ok()) }

    /// Whether something on this desktop shows tray icons.
    pub async fn tray_host(&self) -> bool {
        let Some(bus) = &self.0 else { return false };
        let ask = async { Ok::<_, anyhow::Error>(zbus::fdo::DBusProxy::new(bus).await?.name_has_owner("org.kde.StatusNotifierWatcher".try_into()?).await?) };
        ask.await.unwrap_or(false)
    }

    pub async fn show(&self, count: u64) {
        let Some(bus) = &self.0 else { return };
        let data = std::collections::HashMap::from([("count", zbus::Variant::from(count as i64)), ("count-visible", zbus::Variant::from(count > 0))]);
        if let Err(e) = bus.emit_signal(None::<&str>, "/com/canonical/unity/launcherentry/tessera", "com.canonical.Unity.LauncherEntry", "Update", &("application://tessera.desktop", data)).await { tracing::info!("no badge: {e}"); }
    }
}

/// The desktop finds the window by its name here.
pub fn set_window(_: &eframe::Frame) {}

fn autostart_file() -> Result<PathBuf> { Ok(directories::BaseDirs::new().context("no home folder")?.config_dir().join("autostart/tessera.desktop")) }

pub fn set_autostart(on: bool) -> Result<()> {
    let file = autostart_file()?;
    if !on { return match std::fs::remove_file(file) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()), _ => Ok(()) }; }
    std::fs::create_dir_all(file.parent().context("no folder")?)?;
    // Quoted for the desktop entry format, which has its own special characters.
    let program = std::env::current_exe()?.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"").replace('`', "\\`").replace('$', "\\$").replace('%', "%%");
    Ok(std::fs::write(file, format!("[Desktop Entry]\nType=Application\nName=Tessera\nExec=\"{program}\" --hidden\nIcon=tessera\nTerminal=false\n"))?)
}

const PATH: &str = "/chat/tessera/App";

/// One running app per data folder, reachable by later launches.
fn bus_name() -> String { format!("chat.tessera.App.i{}", place()) }

struct Door(Asked);

#[zbus::interface(name = "chat.tessera.App")]
impl Door {
    fn open(&self, link: String) { (self.0)(if link.is_empty() { Ask::Show } else { Ask::Link(link) }); }
}

/// Hands over to an app that is already running; true if there was one.
pub fn hand_over(link: &str) -> bool {
    let call = async {
        let bus = zbus::Connection::session().await?;
        let name = bus_name();
        let running = zbus::fdo::DBusProxy::new(&bus).await?.name_has_owner(name.as_str().try_into()?).await?;
        if running { bus.call_method(Some(name.as_str()), PATH, Some("chat.tessera.App"), "Open", &(link,)).await?; }
        Ok::<_, anyhow::Error>(running)
    };
    tokio::runtime::Builder::new_current_thread().enable_all().build().is_ok_and(|r| r.block_on(call).unwrap_or(false))
}

/// Keeps the door open for as long as the result is held.
pub async fn listen(asked: Asked) -> Option<zbus::Connection> {
    let made = async { zbus::connection::Builder::session().name(bus_name()).serve_at(PATH, Door(asked)).build().await }.await;
    made.inspect_err(|e| tracing::info!("other launches can't reach this one: {e}")).ok()
}

/// Another program that works for this one.
pub fn program(name: impl AsRef<std::ffi::OsStr>) -> std::process::Command { std::process::Command::new(name) }

/// The tray notices by itself that the app is gone.
pub fn leave() {}

/// The desktop entry already says which links open here.
pub fn set_links(_: bool) -> Result<()> { Ok(()) }

/// Only Windows marks files that came from others.
pub fn from_outside(_: &std::path::Path) {}

/// Messages that wait to be clicked, each with a thread. Some desktops never say that one is gone.
static WAITING: AtomicUsize = AtomicUsize::new(0);

/// Shows a message and calls `clicked` when it's clicked. Desktops may read the text as markup.
pub fn notify(title: &str, body: &str, loud: bool, clicked: impl FnOnce() + Send + 'static) -> Result<()> {
    let mut n = notify_rust::Notification::new();
    n.appname("Tessera").summary(title).icon("tessera").action("default", crate::i18n::t("Open"));
    if !body.is_empty() { n.body(&crate::backend::escape(body)); }
    if loud { n.sound_name("message-new-instant"); }
    let shown = n.show()?;
    if WAITING.fetch_add(1, Ordering::Relaxed) >= 16 { WAITING.fetch_sub(1, Ordering::Relaxed); return Ok(()); }
    // Waits for a click, or for the message to go away.
    std::thread::spawn(move || { shown.wait_for_action(|action| if action == "default" { clicked(); }); WAITING.fetch_sub(1, Ordering::Relaxed); });
    Ok(())
}
