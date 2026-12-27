//! The window on Linux.
use gtk::prelude::*;
use wry::{WebContext, WebViewBuilderExtUnix};

pub fn show(title: &str, url: &str, home: &str) -> Result<(), Box<dyn std::error::Error>> {
    gtk::init()?;
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title(title);
    window.set_default_size(760, 560);
    let area = gtk::Box::new(gtk::Orientation::Vertical, 0);
    window.add(&area);
    let mut context = WebContext::new(None);
    let view = crate::page(&mut context, url, home, gtk::main_quit).build_gtk(&area)?;
    window.connect_delete_event(|_, _| { gtk::main_quit(); gtk::glib::Propagation::Proceed });
    window.show_all();

    let (tx, rx) = std::sync::mpsc::channel::<Option<String>>();
    crate::listen(move |line| tx.send(line).is_ok());
    gtk::glib::timeout_add_local(std::time::Duration::from_millis(15), move || {
        while let Ok(message) = rx.try_recv() {
            let Some(message) = message else { gtk::main_quit(); return gtk::glib::ControlFlow::Break };
            crate::deliver(&view, &message);
        }
        gtk::glib::ControlFlow::Continue
    });
    gtk::main();
    Ok(())
}
