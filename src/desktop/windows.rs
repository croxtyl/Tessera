//! Windows: a tray icon with a thread of its own, and a named pipe for other launches.
use super::{Asked, SHOWN, mark, place};
use crate::{i18n::t, model::Ask};
use anyhow::Result;
use std::{io::Write, os::windows::process::CommandExt, sync::{Arc, Mutex, atomic::{AtomicIsize, AtomicU64, Ordering}, mpsc}, thread::JoinHandle, time::{Duration, Instant}};
use tokio::{io::AsyncReadExt, net::windows::named_pipe::ServerOptions, sync::oneshot};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent, menu::{Menu, MenuEvent, MenuItem}};
use windows_sys::Win32::{System::Threading::{CREATE_NO_WINDOW, GetCurrentThreadId}, UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, SetTimer, TranslateMessage, WM_NULL}};

enum Order { Show(bool, u64), Stop }

/// The thread that owns the icon. Windows sends an icon's events to the thread that made it.
struct Keeper { id: u32, orders: mpsc::Sender<Order>, thread: JoinHandle<()> }
static KEEPER: Mutex<Option<Keeper>> = Mutex::new(None);

impl Keeper {
    fn tell(&self, order: Order) {
        let _ = self.orders.send(order);
        // Wakes it up. If a menu is open this gets lost, and the timer does it.
        unsafe { PostThreadMessageW(self.id, WM_NULL, 0, 0); }
    }
}

/// The icon next to the clock.
pub struct Tray(bool);

fn picture(unread: bool, mentions: u64) -> Result<Icon> { Ok(Icon::from_rgba(mark(32, unread, mentions > 0), 32, 32)?) }

fn icon(asked: Asked) -> Result<TrayIcon> {
    let (open, quit) = (MenuItem::new(t("Open Tessera"), true, None), MenuItem::new(t("Quit"), true, None));
    let leave = quit.id().clone();
    let clicked = asked.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| clicked(if e.id == leave { Ask::Quit } else { Ask::Show }))));
    TrayIconEvent::set_event_handler(Some(move |e| if matches!(e, TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }) { asked(Ask::Show); }));
    Ok(TrayIconBuilder::new().with_menu(Box::new(Menu::with_items(&[&open, &quit])?)).with_menu_on_left_click(false).with_tooltip("Tessera").with_icon(picture(false, 0)?).build()?)
}

fn keep(asked: Asked, orders: &mpsc::Receiver<Order>, ready: oneshot::Sender<Result<u32>>) {
    let icon = match icon(asked) { Ok(icon) => icon, Err(e) => { let _ = ready.send(Err(e)); return; } };
    let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));
    unsafe { SetTimer(std::ptr::null_mut(), 0, 1_000, None); }
    let mut message: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe { TranslateMessage(&message); DispatchMessageW(&message); }
        loop {
            match orders.try_recv() {
                Ok(Order::Show(unread, mentions)) => {
                    let _ = picture(unread, mentions).map(|p| icon.set_icon(Some(p)));
                    let _ = icon.set_tooltip(Some(if mentions > 0 { format!("Tessera ({mentions})") } else { "Tessera".into() }));
                }
                // Dropping the icon takes it off the taskbar.
                Ok(Order::Stop) | Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
    }
}

impl Tray {
    pub async fn start(asked: Asked) -> Self {
        let (orders, rx) = mpsc::channel();
        let (ready, made) = oneshot::channel();
        let Ok(thread) = std::thread::Builder::new().name("tray".into()).spawn(move || keep(asked, &rx, ready)) else { return Self(false) };
        match made.await {
            Ok(Ok(id)) => { *KEEPER.lock().unwrap() = Some(Keeper { id, orders, thread }); SHOWN.store(true, Ordering::Relaxed); Self(true) }
            Ok(Err(e)) => { tracing::info!("no tray here: {e:#}"); Self(false) }
            Err(_) => Self(false),
        }
    }

    pub fn missing(&self) -> bool { !self.0 }

    pub fn visible(&self, on: bool) { SHOWN.store(on && self.0, Ordering::Relaxed); }

    pub async fn show(&self, unread: bool, mentions: u64) { if let Some(k) = &*KEEPER.lock().unwrap() { k.tell(Order::Show(unread, mentions)); } }

    pub async fn stop(&mut self) {
        SHOWN.store(false, Ordering::Relaxed);
        self.0 = false;
        if let Some(k) = KEEPER.lock().unwrap().take() { k.tell(Order::Stop); }
    }
}

/// Takes the icon away; Windows would keep showing it until the mouse passes over it.
pub fn leave() {
    let Some(k) = KEEPER.lock().unwrap().take() else { return };
    k.tell(Order::Stop);
    let begun = Instant::now();
    while !k.thread.is_finished() && begun.elapsed() < Duration::from_millis(1_500) { std::thread::sleep(Duration::from_millis(10)); }
}

/// The window that the taskbar shows, and how many messages wait. Zero if there is none.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Tells which window is there now. It is a new one each time it comes back from the tray.
pub fn set_window(frame: &eframe::Frame) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(RawWindowHandle::Win32(handle)) = frame.window_handle().map(|h| h.as_raw()) else { return };
    if WINDOW.swap(handle.hwnd.get(), Ordering::Relaxed) != handle.hwnd.get() && WAITING.load(Ordering::Relaxed) > 0 { std::thread::spawn(number); }
}

/// Puts the number of waiting messages onto the program's place in the taskbar.
fn number() {
    if let Err(e) = lay() { tracing::info!("no number in the taskbar: {e}"); }
}

fn lay() -> windows::core::Result<()> {
    use windows::{Win32::{Foundation::HWND, System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize}, UI::{Shell::{ITaskbarList3, TaskbarList}, WindowsAndMessaging::{CreateIcon, DestroyIcon, HICON}}}, core::PCWSTR};
    const SIDE: usize = 32;
    let (window, count) = (HWND(WINDOW.load(Ordering::Relaxed) as *mut _), WAITING.load(Ordering::Relaxed));
    if window.0.is_null() { return Ok(()); }
    // Called on a thread that does nothing else, so its part of COM can end with it. What the icon is made of outlives the call.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let done = (|| {
            let bar: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
            bar.HrInit()?;
            if count == 0 { return bar.SetOverlayIcon(window, HICON::default(), PCWSTR::null()); }
            let mut pixels = super::number(SIDE, count);
            // Windows wants blue first.
            for p in pixels.chunks_exact_mut(4) { p.swap(0, 2); }
            let mask = [0u8; SIDE * SIDE / 8];
            let icon = CreateIcon(None, SIDE as i32, SIDE as i32, 1, 32, mask.as_ptr(), pixels.as_ptr())?;
            let words: Vec<u16> = format!("{count}\0").encode_utf16().collect();
            let shown = bar.SetOverlayIcon(window, icon, PCWSTR(words.as_ptr()));
            let _ = DestroyIcon(icon);
            shown
        })();
        CoUninitialize();
        done
    }
}

pub struct Badge;

impl Badge {
    pub async fn new() -> Self { Self }
    pub async fn tray_host(&self) -> bool { true }
    pub async fn show(&self, count: u64) { WAITING.store(count, Ordering::Relaxed); std::thread::spawn(number); }
}

pub fn set_autostart(on: bool) -> Result<()> {
    let list = windows_registry::CURRENT_USER.create(r"Software\Microsoft\Windows\CurrentVersion\Run")?;
    if on { list.set_string("Tessera", format!("\"{}\" --hidden", std::env::current_exe()?.display()))?; }
    else if list.get_string("Tessera").is_ok() { list.remove_value("Tessera")?; }
    Ok(())
}

/// Lets `matrix:` links open this app.
pub fn set_links(on: bool) -> Result<()> {
    let kind = r"Software\Classes\matrix";
    if on {
        let key = windows_registry::CURRENT_USER.create(kind)?;
        key.set_string("", "URL:Matrix")?;
        key.set_string("URL Protocol", "")?;
        windows_registry::CURRENT_USER.create(format!(r"{kind}\shell\open\command"))?.set_string("", format!("\"{}\" \"%1\"", std::env::current_exe()?.display()))?;
    } else if windows_registry::CURRENT_USER.open(kind).is_ok() { windows_registry::CURRENT_USER.remove_tree(kind)?; }
    Ok(())
}

/// Marks a saved file as one that came from someone else, so that Windows warns before it runs.
pub fn from_outside(path: &std::path::Path) {
    let mut mark = path.as_os_str().to_owned();
    mark.push(":Zone.Identifier");
    // Not every disk can keep this.
    if let Err(e) = std::fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n") { tracing::info!("couldn't mark a file as downloaded: {e}"); }
}

fn pipe() -> String { format!(r"\\.\pipe\tessera-{}", place()) }

/// Hands over to an app that is already running; true if there was one.
pub fn hand_over(link: &str) -> bool {
    /// Windows' word for a pipe that is there, but talks to someone else right now.
    const BUSY: i32 = 231;
    for _ in 0..20 {
        match std::fs::OpenOptions::new().write(true).open(pipe()) {
            Ok(mut pipe) => {
                // Otherwise the running app isn't allowed to come to the front.
                unsafe { AllowSetForegroundWindow(ASFW_ANY); }
                return pipe.write_all(link.as_bytes()).is_ok();
            }
            Err(e) if e.raw_os_error() == Some(BUSY) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return false,
        }
    }
    true
}

pub struct Door(tokio::task::JoinHandle<()>);
impl Drop for Door { fn drop(&mut self) { self.0.abort(); } }

/// Keeps the door open for as long as the result is held.
pub async fn listen(asked: Asked) -> Option<Door> {
    // Only this user may write to it, and only from this computer; both are what Windows does by itself.
    let mut server = ServerOptions::new().first_pipe_instance(true).access_outbound(false).create(pipe()).inspect_err(|e| tracing::info!("other launches can't reach this one: {e}")).ok()?;
    Some(Door(tokio::spawn(async move {
        loop {
            if server.connect().await.is_err() { return; }
            let Ok(next) = ServerOptions::new().access_outbound(false).create(pipe()) else { return };
            let caller = std::mem::replace(&mut server, next);
            let mut link = String::new();
            let read = tokio::time::timeout(Duration::from_secs(2), caller.take(4_096).read_to_string(&mut link)).await;
            // The other side hanging up is how the link ends.
            if matches!(read, Ok(Ok(_))) || !link.is_empty() { asked(if link.is_empty() { Ask::Show } else { Ask::Link(link) }); }
        }
    })))
}

/// Another program that works for this one, without a console window of its own.
pub fn program(name: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut program = std::process::Command::new(name);
    program.creation_flags(CREATE_NO_WINDOW);
    program
}

/// Shows a message and calls `clicked` when it's clicked.
pub fn notify(title: &str, body: &str, loud: bool, clicked: impl FnOnce() + Send + 'static) -> Result<()> {
    // Without an entry of its own, Windows says that the message is from PowerShell.
    windows_registry::CURRENT_USER.create(r"Software\Classes\AppUserModelId\chat.tessera.App")?.set_string("DisplayName", "Tessera")?;
    let mut n = notify_rust::Notification::new();
    n.app_id("chat.tessera.App").summary(title).body(body);
    if loud { n.sound_name("Default"); }
    let shown = n.show()?;
    // Waits for a click, or for the message to go away.
    std::thread::spawn(move || shown.wait_for_response(move |r: &notify_rust::NotificationResponse| if matches!(r, notify_rust::NotificationResponse::Default) { clicked(); }));
    Ok(())
}
