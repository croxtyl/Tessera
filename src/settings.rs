//! Preferences of this computer, kept next to the session.
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Look { #[default] System, Dark, Light }

/// How messages are laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout { #[default] Modern, Bubbles, /** Names and text next to each other, as in IRC programs. */ Irc }

/// What the conversation shows, and how.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub layout: Layout,
    pub deleted: bool, pub pictures: bool, pub names: bool, /** Everything a room contains, for developers. */ pub hidden: bool,
    pub readers: bool, pub typing: bool, pub times: bool,
    /// Empty follows the computer. Otherwise a name like `Europe/Warsaw`.
    pub zone: String,
    pub large_pictures: bool, pub play_gifs: bool, pub play_videos: bool,
    pub long_code: bool, pub code_lines: bool, pub big_emoji: bool, pub effects: bool, pub maths: bool, pub reaction_pictures: bool,
    pub newest_after_sending: bool,
    /// Loads older messages as soon as one scrolls up to the oldest. Otherwise there is a button for that.
    pub older_by_itself: bool,
}

impl Default for View {
    fn default() -> Self { Self { layout: Layout::Modern, deleted: true, pictures: true, names: true, hidden: false, readers: true, typing: true, times: false, zone: String::new(), large_pictures: false, play_gifs: false, play_videos: false, long_code: false, code_lines: true, big_emoji: true, effects: true, maths: false, reaction_pictures: true, newest_after_sending: true, older_by_itself: false } }
}

/// Helpers while writing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Writing { pub suggest_emoji: bool, pub replace_emoji: bool, /** Typing a quote or bracket puts it around what is marked. */ pub surround: bool, /** After a name at the start of a message. */ pub colon: bool, pub stickers: bool, pub polls: bool, /** Takes out where a photo was made, and with what. */ pub clean_pictures: bool }

impl Default for Writing { fn default() -> Self { Self { suggest_emoji: true, replace_emoji: true, surround: false, colon: true, stickers: true, polls: true, clean_pictures: true } } }

/// The order of rooms inside each section.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order { #[default] Activity, /** What needs attention first. */ Unread, Alphabet }

/// How video is sent. Zero leaves a number to the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Quality { pub height: u32, pub fps: u32, pub kbps: u32, pub codec: String }

impl Default for Quality { fn default() -> Self { Self { height: 0, fps: 0, kbps: 0, codec: "vp8".into() } } }

pub const CODECS: [&str; 4] = ["vp8", "vp9", "h264", "av1"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Calls {
    pub echo_cancellation: bool, pub noise_suppression: bool, pub auto_gain: bool,
    /// Nothing, `blur`, or the path of a picture that is shown behind the user.
    pub background: String,
    /// Shows the own picture like a mirror does. Others always see it the right way around.
    pub mirror: bool,
    /// When someone joins, leaves, reacts or raises a hand.
    pub sounds: bool, /** In percent. */ pub loudness: u32,
    pub reactions: bool, /** How long a hand has been up. */ pub hand_timer: bool,
    pub camera: Quality, pub screen: Quality,
}

impl Default for Calls {
    fn default() -> Self { Self { echo_cancellation: true, noise_suppression: true, auto_gain: true, background: String::new(), mirror: true, sounds: true, loudness: 50, reactions: true, hand_timer: false, camera: Quality::default(), screen: Quality::default() } }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub look: Look,
    /// Empty follows the system.
    pub language: String,
    pub zoom: f32,
    pub compact: bool,
    /// Whether the spaces are shown with their names.
    pub wide_rail: bool,
    /// Whether the list of conversations shows what was said last.
    pub last_messages: bool,
    pub order: Order,
    /// Sections of the room list that are closed.
    pub closed: std::collections::BTreeSet<String>,
    pub show_joins: bool,
    pub clock_24h: bool,
    pub enter_sends: bool,
    pub markdown: bool,
    pub send_receipts: bool,
    /// Tells others that the user is online while the window is used.
    pub send_presence: bool,
    pub send_typing: bool,
    pub link_previews: bool,
    /// Tells the server about links in rooms it otherwise couldn't read.
    pub link_previews_encrypted: bool,
    pub load_pictures: bool,
    pub notifications: bool,
    pub notification_text: bool,
    pub sounds: bool,
    pub tray: bool,
    pub autostart: bool,
    pub spelling: bool,
    pub dictionary: String,
    pub developer: bool,
    /// Announces calls the newer way, where the server can.
    pub new_calls: bool,
    /// Direct calls only through the server's relay, which hides our address from the other side.
    pub relay_only: bool,
    /// Keys of messages only go to sessions that were verified. Read when the app starts.
    pub only_verified: bool,
    /// Windows only: whether `matrix:` links open here.
    pub open_links: bool,
    pub microphone: String,
    pub speaker: String,
    pub camera: String,
    pub calls: Calls,
    pub view: View,
    pub writing: Writing,
    /// The name of an installed font, empty for the one that comes along.
    pub font: String,
    /// Colours in the form that Element's own themes have, or empty.
    pub colours: String,
    /// Asks before the last window closes for good.
    pub warn_quit: bool,
    /// Keeps the window out of screenshots, where the system can do that.
    pub shy: bool,
    /// Looks for newer versions once a day.
    pub updates: bool,
    /// Searches of the last days, newest first.
    pub searches: Vec<String>,
    /// Also list public rooms that aren't for everyone.
    pub nsfw: bool,
    /// Whether Home has the rooms of spaces too.
    pub home_all: bool,
    /// Others may know the time zone.
    pub tell_zone: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            look: Look::System, language: String::new(), zoom: 1.0, compact: false, wide_rail: false, last_messages: true, order: Order::Activity, closed: Default::default(), show_joins: true, clock_24h: true, enter_sends: true, markdown: true,
            send_receipts: true, send_presence: true, send_typing: true, link_previews: true, link_previews_encrypted: false, load_pictures: true, notifications: true,
            notification_text: true, sounds: true, tray: true, autostart: false, spelling: true, dictionary: String::new(), developer: false, new_calls: false, relay_only: false, only_verified: false, open_links: false,
            microphone: String::new(), speaker: String::new(), camera: String::new(), calls: Calls::default(), view: View::default(), writing: Writing::default(),
            font: String::new(), colours: String::new(), warn_quit: false, shy: false, updates: false, searches: Vec::new(), nsfw: false, home_all: true, tell_zone: false,
        }
    }
}

/// Unreadable preferences are no reason not to start.
pub fn load(dir: &Path) -> Settings {
    std::fs::read(dir.join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(dir: &Path, settings: &Settings) -> Result<()> {
    crate::backend::session::private_folder(dir)?;
    // A name of its own, so two at once don't take each other's file away.
    static SAVED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let partial = dir.join(format!("settings.partial{}", SAVED.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::write(&partial, serde_json::to_vec_pretty(settings)?)?;
    Ok(std::fs::rename(partial, dir.join("settings.json"))?)
}
