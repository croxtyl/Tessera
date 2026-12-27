//! The system's own windows for picking files. They wait for the user in a thread of their own, so that messages,
//! calls and everything else go on in the meantime.
use crate::backend::Command;
use std::{path::PathBuf, sync::{Mutex, atomic::{AtomicBool, Ordering}}};

pub(super) enum Kind { /** With the suggested name. */ Save(String), Open, OpenSeveral, Picture }

/// What to do with the files that were picked.
#[allow(clippy::large_enum_variant)]
pub(super) enum Choice { Do(Command), Upload { room: String, paths: Vec<PathBuf>, thread: bool } }

static OPEN: AtomicBool = AtomicBool::new(false);
static CHOSEN: Mutex<Vec<Choice>> = Mutex::new(Vec::new());

/// Only one of them can be open.
pub(super) fn ask(ctx: &egui::Context, kind: Kind, then: impl FnOnce(Vec<PathBuf>) -> Option<Choice> + Send + 'static) {
    if OPEN.swap(true, Ordering::Relaxed) { return; }
    let ctx = ctx.clone();
    let asked = std::thread::Builder::new().name("files".into()).spawn(move || {
        let window = rfd::FileDialog::new();
        let paths = match kind {
            Kind::Save(name) => window.set_file_name(name).save_file().into_iter().collect(),
            Kind::Open => window.pick_file().into_iter().collect(),
            Kind::OpenSeveral => window.pick_files().unwrap_or_default(),
            Kind::Picture => window.add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file().into_iter().collect::<Vec<_>>(),
        };
        if !paths.is_empty() && let Some(choice) = then(paths) { CHOSEN.lock().unwrap().push(choice); }
        OPEN.store(false, Ordering::Relaxed);
        ctx.request_repaint();
    });
    if let Err(e) = asked { tracing::warn!("couldn't ask for a file: {e}"); OPEN.store(false, Ordering::Relaxed); }
}

pub(super) fn chosen() -> Vec<Choice> { std::mem::take(&mut CHOSEN.lock().unwrap()) }
