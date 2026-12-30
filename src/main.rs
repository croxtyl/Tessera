// A console window would open next to the app.
#![cfg_attr(windows, windows_subsystem = "windows")]
use std::{cell::RefCell, rc::Rc, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}}, time::{Duration, Instant}};
use tessera::{backend::{Backend, Command}, desktop, model::{Ask, Picture}, ui::{Interface, theme}};

/// Whether nobody looks closely: the window isn't in use, and nothing in it moves.
static CALM: AtomicBool = AtomicBool::new(false);
/// Counts the changes that the backend reported.
static NEWS: AtomicU64 = AtomicU64::new(0);

/// One window. The rest outlives it, as closing the window can leave the app in the tray.
struct App { backend: Rc<Backend>, interface: Rc<RefCell<Interface>>, leaving: Rc<RefCell<bool>>, title: String, /** What of [`NEWS`] was drawn. */ drawn: u64 }

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        desktop::set_window(frame);
        let ask = self.backend.state().ask.clone();
        match ask {
            Some(Ask::Show) => {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
                self.backend.send(Command::ClearAsk);
            }
            Some(Ask::Quit) => { *self.leaving.borrow_mut() = true; self.backend.send(Command::ClearAsk); ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close); }
            // The interface follows the link itself.
            _ => {}
        }
        if ui.input(|i| i.viewport().close_requested()) {
            let asked = ui.ctx().data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("quit"))).is_some();
            if asked { *self.leaving.borrow_mut() = true; }
            let state = self.backend.state();
            let ends = *self.leaving.borrow() || !desktop::tray_shown() || !state.settings.tray;
            if ends && self.interface.borrow_mut().hold_quit(&state) { ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose); }
        }
        let focused = ui.input(|i| i.viewport().focused.unwrap_or(true));
        self.backend.set_focused(focused);
        // Sizes that only became known while drawing are right in the picture after that.
        let news = NEWS.load(Ordering::Relaxed);
        if news != self.drawn { self.drawn = news; ui.ctx().request_repaint_after(Duration::from_millis(5)); }
        let (commands, unread) = {
            let mut state = self.backend.state();
            CALM.store(!focused && state.call.is_none() && state.playback.is_none() && state.recording.is_none(), Ordering::Relaxed);
            let mut interface = self.interface.borrow_mut();
            let commands = interface.show(ui, &state);
            state.release(&interface.drawn());
            (commands, state.rooms.iter().filter(|r| !r.muted).map(|r| r.mentions).sum::<u64>())
        };
        let title = if unread > 0 { format!("Tessera ({unread})") } else { "Tessera".into() };
        if title != self.title { ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(title.clone())); self.title = title; }
        for command in commands { self.backend.send(command); }
    }
}

/// Windows without a graphics driver of its own, as in many virtual machines, has no usable OpenGL but still DirectX.
/// Such a failure can't be undone inside a running program, so another run goes on from there, and later ones start with it.
#[cfg(windows)]
mod directx {
    use std::path::PathBuf;
    const PARENT: &str = "TESSERA_DIRECTX_AFTER";

    fn note() -> Option<PathBuf> { Some(tessera::backend::session::data_dir().ok()?.join("directx")) }
    pub fn wanted() -> bool { std::env::var_os(PARENT).is_some() || note().is_some_and(|n| n.exists()) }

    /// Lets the run that failed end first, as it still holds the account.
    pub fn wait() {
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject}};
        let Some(parent) = std::env::var(PARENT).ok().and_then(|p| p.parse().ok()) else { return };
        unsafe { let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, parent); if !handle.is_null() { WaitForSingleObject(handle, 10_000); CloseHandle(handle); } }
    }

    /// Never comes back if the other run could be started.
    pub fn switch() {
        let Some(note) = note() else { return };
        // Before the first sign-in there is no data folder yet.
        if let Some(folder) = note.parent() { let _ = std::fs::create_dir_all(folder); }
        let _ = std::fs::write(note, "OpenGL didn't work here. Remove this file to try it again.\n");
        let Ok(this) = std::env::current_exe() else { return };
        if std::process::Command::new(this).args(std::env::args_os().skip(1)).env(PARENT, std::process::id().to_string()).spawn().is_ok() { std::process::exit(0); }
    }

    /// It didn't work either, so the next run tries both again.
    pub fn forget() { if let Some(note) = note() { let _ = std::fs::remove_file(note); } }
}

/// A program without a console would otherwise end without a word.
fn complain(problem: &str) {
    eprintln!("Tessera can't open its window: {problem}");
    #[cfg(windows)]
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Tessera").set_description(format!("Tessera can't open its window. A newer graphics driver may help.\n\n{problem}")).show();
}

fn window() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_app_id("tessera").with_inner_size([1180.0, 760.0]).with_min_inner_size([720.0, 480.0])
            .with_icon(egui::IconData { rgba: desktop::mark(128, false, false), width: 128, height: 128 }),
        #[cfg(windows)]
        renderer: if directx::wanted() { eframe::Renderer::Wgpu } else { eframe::Renderer::Glow },
        ..Default::default()
    }
}

/// Waits in the tray. True once the window is wanted, false to quit.
fn wait_in_tray(backend: &Backend) -> bool {
    backend.set_focused(false);
    loop {
        let ask = backend.state().ask.clone();
        match ask {
            Some(Ask::Quit) => return false,
            Some(_) => return true,
            // Turned off, or its place is gone: nothing else could bring the window back.
            None if !desktop::tray_shown() => return true,
            None => std::thread::park_timeout(Duration::from_secs(60)),
        }
    }
}

fn main() -> eframe::Result {
    desktop::thrift();
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into())).init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if tessera::pdf::child(&arguments) { return Ok(()); }
    if arguments.iter().any(|a| a == "--version") { println!("Tessera {}", env!("CARGO_PKG_VERSION")); return Ok(()); }
    // Another account has its own folder, and so its own window, keys and settings.
    let profile = arguments.iter().position(|a| a == "--profile").and_then(|i| arguments.get(i + 1)).cloned();
    if let Some(name) = &profile {
        let Some(dir) = tessera::profiles::folder(name) else { eprintln!("A profile's name can only have letters, digits, - and _."); std::process::exit(2) };
        // Nothing else runs yet that could read it.
        unsafe { std::env::set_var("TESSERA_DATA_DIR", dir) };
    }
    #[cfg(windows)]
    directx::wait();
    let link = arguments.iter().enumerate().find(|(i, a)| !a.starts_with('-') && (*i == 0 || arguments[i - 1] != "--profile")).map(|(_, a)| a.clone()).unwrap_or_default();
    // Two of them would fight over the same keys and history.
    if desktop::hand_over(&link) { return Ok(()); }

    let shown = Arc::new(Mutex::new(None::<egui::Context>));
    let (window_now, main) = (shown.clone(), std::thread::current());
    let backend = Rc::new(Backend::start(move || match &*window_now.lock().unwrap() { Some(ctx) => {
        NEWS.fetch_add(1, Ordering::Relaxed);
        // Changes come in bursts, and one picture is enough for all of them.
        ctx.request_repaint_after(Duration::from_millis(if CALM.load(Ordering::Relaxed) { 100 } else { 5 }));
    } None => main.unpark() }));
    if !link.is_empty() { backend.ask(Ask::Link(link)); }
    let (interface, leaving) = (Rc::new(RefCell::new(Interface::new())), Rc::new(RefCell::new(false)));

    let mut minimized = false;
    if arguments.iter().any(|a| a == "--hidden") {
        // The tray may start at the same moment as this.
        let begun = Instant::now();
        while !desktop::tray_shown() && begun.elapsed() < Duration::from_secs(10) { std::thread::sleep(Duration::from_millis(100)); }
        minimized = !desktop::tray_shown();
        if !minimized && !wait_in_tray(&backend) { return Ok(()); }
    }
    loop {
        let app = App { backend: backend.clone(), interface: interface.clone(), leaving: leaving.clone(), title: "Tessera".into(), drawn: 0 };
        let now = shown.clone();
        // Some of its parts panic when there is no way to draw.
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| eframe::run_native("Tessera", window(), Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            app.interface.borrow_mut().new_window();
            if minimized { cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)); }
            *now.lock().unwrap() = Some(cc.egui_ctx.clone());
            Ok(Box::new(app))
        }))));
        // Once there was a window, whatever happened had another reason.
        let opened = shown.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        let ended = match ended {
            Ok(ended) => ended,
            Err(panic) if opened => std::panic::resume_unwind(panic),
            Err(panic) => Err(eframe::Error::AppCreation(panic.downcast::<String>().map_or_else(|p| p.downcast::<&str>().map_or("unknown".into(), |p| p.to_string()), |p| *p).into())),
        };
        if let Err(e) = ended {
            #[cfg(windows)]
            if !opened { if directx::wanted() { directx::forget(); } else { directx::switch(); } }
            complain(&e.to_string());
            return Err(e);
        }
        minimized = false;
        *shown.lock().unwrap() = None;
        // Nobody looks at the pictures of a call now.
        backend.send(Command::Preview(false));
        if backend.in_call() { backend.send(Command::CallView(Default::default())); }
        {
            let mut state = backend.state();
            // A link that waits for the sign-in would open the window again at once.
            state.ask = None;
            // They went with the window, and the next one loads what it shows.
            state.pictures.retain(|_, p| matches!(p, Picture::Loading));
            state.moving.clear();
        }
        desktop::give_back();
        // Closing the window ends the app only if the tray can't bring it back.
        let stay = !*leaving.borrow() && desktop::tray_shown() && backend.state().settings.tray;
        if !stay || !wait_in_tray(&backend) { break; }
    }

    // Leaves the call properly, so others don't see us linger in it.
    if backend.in_call() {
        backend.send(Command::LeaveCall);
        let begun = Instant::now();
        while begun.elapsed().as_secs() < 5 && backend.in_call() { std::thread::sleep(Duration::from_millis(30)); }
    }
    desktop::leave();
    Ok(())
}
