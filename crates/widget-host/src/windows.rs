//! The window on Windows, with the system's WebView2 in it.
use tao::{dpi::LogicalSize, event::{Event, WindowEvent}, event_loop::{ControlFlow, EventLoopBuilder}, window::WindowBuilder};
use wry::WebContext;

pub fn show(title: &str, url: &str, home: &str) -> Result<(), Box<dyn std::error::Error>> {
    let events = EventLoopBuilder::<Option<String>>::with_user_event().build();
    let window = WindowBuilder::new().with_title(title).with_inner_size(LogicalSize::new(760.0, 560.0)).build(&events)?;
    // It would otherwise put its files next to the program, where it may not be allowed to write.
    let mut context = WebContext::new(Some(std::env::temp_dir().join("tessera-widget")));
    let quit = events.create_proxy();
    let view = crate::page(&mut context, url, home, move || { let _ = quit.send_event(None); }).build(&window)?;
    let app = events.create_proxy();
    crate::listen(move |line| app.send_event(line).is_ok());
    events.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        // Both have to live as long as the window is there.
        let _ = (&window, &context);
        match event {
            Event::UserEvent(Some(message)) => crate::deliver(&view, &message),
            Event::UserEvent(None) | Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            _ => {}
        }
    })
}
