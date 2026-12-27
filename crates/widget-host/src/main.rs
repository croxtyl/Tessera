//! Shows one widget. The first line on standard input says which; after that
//! every line, in either direction, is one message of the widget API. The one
//! exception is `loaded`, which says that the page is there.
#![cfg_attr(windows, windows_subsystem = "windows")]
use std::io::{BufRead, Write};
use wry::{WebContext, WebViewBuilder};

#[cfg(not(windows))] #[path = "gtk.rs"] mod window;
#[cfg(windows)] #[path = "windows.rs"] mod window;

/// The page is its own parent here, so what it posts there comes back to it.
/// Messages for the app are passed on; those of embedded pages are not.
const BRIDGE: &str = r#"
window.addEventListener('message', event => {
    const m = event.data;
    if (event.source !== window || typeof m !== 'object' || m === null) return;
    const request = m.api === 'fromWidget' && !('response' in m);
    const answer = m.api === 'toWidget' && 'response' in m;
    if (request || answer) window.ipc.postMessage(JSON.stringify(m));
});
"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Standard input isn't kept locked: a thread reads the rest later.
    let mut first = String::new();
    std::io::stdin().read_line(&mut first)?;
    let first: serde_json::Value = serde_json::from_str(&first)?;
    let url = first["url"].as_str().ok_or("no address")?;
    window::show(first["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Widget"), url, &origin(url).ok_or("bad address")?)
}

/// The page itself. `quit` is called when nobody listens to it any more.
fn page<'a>(context: &'a mut WebContext, url: &'a str, home: &str, quit: impl Fn() + 'static) -> WebViewBuilder<'a> {
    // Everything the widget opens elsewhere goes to the browser.
    let (trusted, home) = (home.to_owned(), home.to_owned());
    WebViewBuilder::new_with_web_context(context).with_url(url).with_incognito(true).with_initialization_script(BRIDGE)
        .with_ipc_handler(move |request| {
            // A page that was navigated to must not speak for the widget.
            if origin(&request.uri().to_string()).as_deref() != Some(trusted.as_str()) { return; }
            let mut out = std::io::stdout().lock();
            let sent = writeln!(out, "{}", request.body().replace('\n', " ")).and_then(|()| out.flush());
            if sent.is_err() { quit(); }
        })
        .with_on_page_load_handler(|event, _| if matches!(event, wry::PageLoadEvent::Finished) {
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "loaded").and_then(|()| out.flush());
        })
        .with_navigation_handler(move |to| to == "about:blank" || origin(&to).as_deref() == Some(home.as_str()))
}

/// What the app says, line by line, and `None` once it is gone. `tell` says whether to go on.
fn listen(tell: impl Fn(Option<String>) -> bool + Send + 'static) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) { if !tell(Some(line)) { return; } }
        tell(None);
    });
}

/// Hands one message to the page. Parsed and written again, so it can only ever be data.
fn deliver(view: &wry::WebView, message: &str) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(message) else { return };
    let _ = view.evaluate_script(&format!("window.postMessage({value}, window.location.origin)"));
}

fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    (!host.is_empty()).then(|| format!("{}://{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn origins_are_compared_whole() {
        assert_eq!(super::origin("https://Good.org/a?b").as_deref(), Some("https://good.org"));
        assert_ne!(super::origin("https://good.org.evil.net/"), super::origin("https://good.org/"));
        assert_eq!(super::origin("https://good.org@evil.net/"), super::origin("https://evil.net"));
        assert_eq!(super::origin("javascript:alert(1)"), None);
    }
}
