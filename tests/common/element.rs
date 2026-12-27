//! Element Desktop as the other side of a test, see `element.mjs`.
use super::{Backend, Duration, Instant, State, wait_for};
use serde_json::{Value, json};
use std::{io::{BufRead, BufReader, Write}, process::{Child, ChildStdin, ChildStdout, Command, Stdio}, sync::Mutex};

pub struct Element { child: Mutex<Child>, pipes: Mutex<(ChildStdin, BufReader<ChildStdout>)>, pub user: String, pub device: String }

impl Element {
    /// `ELEMENT_DESKTOP` is the program to run.
    pub fn start(user: &str, second: bool) -> Self {
        assert!(std::env::var_os("ELEMENT_DESKTOP").is_some(), "set ELEMENT_DESKTOP to the element-desktop program");
        let mut child = Command::new("node").arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/common/element.mjs")).args([user, &format!("test-pass-{user}"), if second { "second" } else { "first" }])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("node");
        let pipes = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut element = Self { child: child.into(), pipes: pipes.into(), user: String::new(), device: String::new() };
        let first = element.read();
        let ready = first["ready"].as_str().unwrap_or_else(|| panic!("Element didn't start: {first}")).to_owned();
        (element.user, element.device) = ready.split_once(' ').map(|(a, b)| (a.into(), b.into())).unwrap();
        element
    }

    fn read(&self) -> Value { let mut line = String::new(); self.pipes.lock().unwrap().1.read_line(&mut line).unwrap(); serde_json::from_str(&line).unwrap_or_else(|_| json!({ "error": "Element's driver stopped" })) }

    fn ask(&self, what: Value) -> Result<Value, String> {
        writeln!(self.pipes.lock().unwrap().0, "{what}").map_err(|e| e.to_string())?;
        let mut answer = self.read();
        match answer.get("error") { Some(e) => Err(e.as_str().unwrap_or("?").into()), None => Ok(answer["value"].take()) }
    }

    /// Runs JavaScript in Element. `T` has some tools for it.
    pub fn run(&self, js: &str) -> Value { self.ask(json!({ "do": "page", "js": js })).unwrap_or_else(|e| panic!("{e}\nin {js}")) }

    fn repeat(&self, place: &str, what: &str, js: &str) -> Value {
        let begun = Instant::now();
        loop {
            let last = self.ask(json!({ "do": place, "js": js }));
            if let Ok(v) = &last && !matches!(v, Value::Null | Value::Bool(false)) { return v.clone(); }
            if begun.elapsed() > Duration::from_secs(20) {
                let name = what.replace(|c: char| !c.is_alphanumeric(), "-");
                if let Some(dir) = std::env::var_os("TESSERA_SHOTS") { let _ = self.ask(json!({ "do": "shot", "file": std::path::Path::new(&dir).join(format!("{name}.png")) })); }
                panic!("Element: no {what}: {last:?}");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Waits until the expression is something in Element's window.
    pub fn until(&self, what: &str, js: &str) -> Value { self.repeat("page", what, js) }
    /// The same inside Element Call.
    pub fn call(&self, what: &str, js: &str) -> Value { self.repeat("call", what, js) }

    pub fn type_text(&self, text: &str) { self.ask(json!({ "do": "type", "text": text })).unwrap(); }
    pub fn key(&self, key: &str, vk: u32) { self.ask(json!({ "do": "key", "key": key, "vk": vk })).unwrap(); }
    pub fn shot(&self, name: &str) { if let Some(dir) = std::env::var_os("TESSERA_SHOTS") { let _ = self.ask(json!({ "do": "shot", "file": std::path::Path::new(&dir).join(format!("{name}.png")) })); } }

    pub fn focus_composer(&self) { self.until("message box", "(()=>{const c=document.querySelector('.mx_RoomView_body .mx_BasicMessageComposer_input, .mx_BasicMessageComposer_input');if(!c)return false;c.focus();return document.activeElement===c})()"); }
    /// Writes a message with the keyboard.
    pub fn say(&self, text: &str) { self.focus_composer(); self.type_text(text); self.key("Enter", 13); }

    pub fn open_room(&self, room: &str) { self.run(&format!("mxDispatcher.dispatch({{action:'view_room',room_id:{room:?},metricsTrigger:undefined}})")); self.until("the room", &format!("!!document.querySelector('.mx_RoomView') && T.room({room:?})?.getMyMembership()==='join'")); }
    pub fn join(&self, room: &str) {
        self.until("the invitation", &format!("T.room({room:?})?.getMyMembership()==='invite'"));
        self.run(&format!("mxDispatcher.dispatch({{action:'view_room',room_id:{room:?},metricsTrigger:undefined}})"));
        self.until("the button to accept", "T.press(/^(Accept|Join|Start chatting)/, document.querySelector('.mx_RoomPreviewBar, .mx_RoomView') ?? document)");
        self.until("the room joined", &format!("T.room({room:?})?.getMyMembership()==='join'"));
    }
}

impl Drop for Element { fn drop(&mut self) { let child = self.child.get_mut().unwrap(); let _ = std::process::Command::new("kill").arg(child.id().to_string()).status(); let _ = child.wait(); } }

/// Goes on after a failure, so that one run shows all of them.
#[derive(Default)]
pub struct Report { failed: Vec<String> }

impl Report {
    pub fn step(&mut self, what: &str, check: impl FnOnce()) {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(check)) {
            Ok(()) => println!("ok   {what}"),
            Err(e) => {
                let why = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned())).unwrap_or_default();
                println!("BAD  {what}\n       {}", why.chars().take(700).collect::<String>().replace('\n', "\n       "));
                self.failed.push(what.into());
            }
        }
    }
    pub fn end(self) { assert!(self.failed.is_empty(), "{} failed: {}", self.failed.len(), self.failed.join(", ")); }
}

/// Shorter than usual, as many of these may fail in one run.
pub fn see<T>(who: &Backend, what: &str, check: impl FnMut(&State) -> Option<T>) -> T { wait_for(who, 20, what, check) }
