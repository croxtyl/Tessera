//! Plain data shared between the backend and the interface.
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen { #[default] Starting, SignedOut, Main }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connection { #[default] Connecting, Online, Offline }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Membership { #[default] Joined, Invited, Knocked, Left }

/// Someone is calling. Only shown while they are still in the call.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ring { /** Between two people, without a call server. */ pub direct: bool, pub room: String, pub event_id: String, pub caller: String, pub video: bool }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notify { All, Mentions, Nothing }

/// A room listed in a public directory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed { pub address: String, pub name: String, pub topic: String, pub members: u64, pub joined: bool, pub space: bool }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomRow {
    pub id: String,
    pub name: String,
    pub topic: String,
    pub avatar: Option<String>,
    /// The picture of the other person, for a conversation of two that has none of its own.
    pub other: Option<String>,
    pub preview: String,
    pub time_ms: u64,
    pub unread: u64,
    pub mentions: u64,
    pub marked_unread: bool,
    pub muted: bool,
    /// `None` until the user chose something for this room.
    pub notify: Option<Notify>,
    pub pinned: Vec<String>,
    pub favourite: bool,
    pub low_priority: bool,
    pub direct: bool,
    pub encrypted: bool,
    pub is_space: bool,
    /// Who sent the invitation.
    pub inviter: Option<String>,
    /// The other one in a conversation of two.
    pub partner: Option<String>,
    /// One that is all about its call.
    pub video: bool,
    /// Anyone can join.
    pub public: bool,
    pub members: u64,
    pub in_call: Vec<String>,
    pub membership: Membership,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Attachment { Image, Video, Audio, Voice, File }

#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    pub kind: Attachment,
    /// Serialized Matrix media source, including any decryption key.
    pub source: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
    /// Loudness over time from 0 to 1, for voice messages.
    pub waveform: Vec<f32>,
    /// A smaller picture the sender made, where the server can't make one.
    pub thumbnail: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Poll { pub question: String, /** Results stay hidden until the poll ends. */ pub secret: bool, pub answers: Vec<PollAnswer>, pub closed: bool, pub max: usize }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PollAnswer { pub id: String, pub text: String, pub votes: usize, pub mine: bool }

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Text { plain: String, html: Option<String>, emote: bool, notice: bool },
    Media { media: Media, caption: Option<String> },
    Location { text: String, geo: String },
    Poll(Poll),
    Redacted,
    Undecryptable,
    /// Someone called. How it went is in [`State::calls`].
    Call { video: bool },
    /// Membership and settings changes, shown as a compact line.
    Status(String),
}

impl Default for Body { fn default() -> Self { Self::Status(String::new()) } }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Outcome { /** Too little of the room is loaded to tell. */ #[default] Unknown, Running, Over, Unanswered, /** And by whom. */ Declined(String) }

/// A call as far as the room's history tells about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PastCall { pub video: bool, /** Between two people, without a call server. */ pub direct: bool, pub outcome: Outcome, /** Nobody answered, and the user wasn't the one who called. */ pub missed: bool, /** When people began to talk, or when it started. */ pub since_ms: u64, /** Zero if that isn't known. */ pub length_ms: u64, pub people: Vec<String> }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Around { Online, Away, #[default] Offline }

/// Whether someone is around, and what they say about it themselves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Presence { pub state: Around, pub said: String, /** When they were last active, or zero. */ pub seen_ms: u64 }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Delivery { #[default] Sent, Sending, Failed }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reaction { pub key: String, pub count: usize, pub mine: bool, pub who: Vec<String> }

#[derive(Clone, Debug, PartialEq)]
pub struct Reply { pub event_id: String, pub sender: String, pub text: String }

/// A file on its way to the server. The conversation shows it until its message is there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Upload {
    pub id: u64, pub room: String, /** How the thread began that it belongs to. */ pub thread: Option<String>, pub name: String, pub voice: bool, pub size: u64,
    /** In bytes. Encryption and a second attempt make it more than the size. */ pub sent: u64, /** Zero while the file is made ready. */ pub total: u64,
    /** Once the server has all of it. */ pub event_id: Option<String>, pub error: Option<String>,
}

/// A thread with something new in it, in any room.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FreshThread {
    pub room: String, pub root: String, /** The name of who began it. */ pub sender: String, /** How it began. */ pub text: String,
    /** Of the last message. */ pub time_ms: u64, /** How many messages notify. */ pub count: u64, pub mentions: u64,
    /** The user wrote in it or was mentioned. */ pub mine: bool,
}

/// The own camera, before joining a call.
#[derive(Clone, Debug, Default)]
pub enum Preview { #[default] Off, Seen(std::sync::Arc<Frame>), Failed(String) }

/// Kinds of messages that can be left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort { #[default] Usual, Joins, Picture, Name, Hidden }

/// What a small note tells, so that several of them can be put into one sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change { Joined, Left, Invited, Declined, Withdrawn, /** Would like to join. */ Asked, LetIn, Retracted, Denied, Banned, Unbanned, Removed, Name, Picture, Nothing, Pins, Hidden, /** The room itself. */ Created, /** Anything else about the room. */ Setup }

/// A change and whom it is about, which isn't always who made it.
#[derive(Clone, Debug, PartialEq)]
pub struct Note { pub change: Change, pub user: String, pub name: String, pub avatar: Option<String> }

/// Something that moves over the whole conversation when a message arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect { Confetti, Fireworks, Rain, Snow, Invaders, Hearts }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    /// Stable for the lifetime of the timeline, also while sending.
    pub key: String,
    pub event_id: Option<String>,
    pub sender: String,
    pub sender_name: String,
    pub sender_avatar: Option<String>,
    pub time_ms: u64,
    pub body: Body,
    pub sort: Sort,
    /// For those that can be put together with others.
    pub note: Option<Box<Note>>,
    pub effect: Option<Effect>,
    pub mine: bool,
    pub editable: bool,
    pub edited: bool,
    pub highlighted: bool,
    pub reply: Option<Reply>,
    pub thread_root: Option<String>,
    pub thread_replies: u32,
    /// First web address in the text.
    pub link: Option<String>,
    pub reactions: Vec<Reaction>,
    pub read_by: Vec<String>,
    pub delivery: Delivery,
    pub warning: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row { Message(Box<Message>), Day(u64), Unread, Start }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemberRow { pub user_id: String, pub name: String, pub avatar: Option<String>, pub power: i64, pub invited: bool }

#[derive(Clone, Debug, Default)]
pub struct Timeline { /** How long messages are kept here, in milliseconds. */ pub keep_ms: Option<u64>, pub room: String, pub rows: Vec<Row>, pub loading: bool, pub at_start: bool, pub typing: Vec<String>, /** Shows an older part of the conversation. */ pub focus: Option<String>, pub at_end: bool, /** What was being written here before. */ pub draft: Option<String> }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile { pub user_id: String, pub name: String, pub avatar: Option<String>, pub device_id: String, pub homeserver: String }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Recovery { #[default] Unknown, Enabled, Disabled, Incomplete }

#[derive(Clone, Debug, PartialEq)]
pub enum Stage { Asked, Waiting, /** The other device can scan this instead of comparing pictures. */ Show(Code), /** It was scanned, and the other device says how that went. */ Scanned, Compare(Vec<(String, String)>), Done, Cancelled(String) }

/// Something to scan, row by row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Code { pub width: usize, pub dark: Vec<bool> }

/// Signing in on one device with the help of another.
#[derive(Clone, Debug, PartialEq)]
pub enum Link { Working, Show(Code), /** The other device shows two digits, which have to be typed here. */ Digits, /** The rest happens on a page of the server, which may show these letters. */ Browser(String), Done }

#[derive(Clone, Debug, PartialEq)]
pub struct Verify { pub who: String, pub stage: Stage }

#[derive(Clone, Debug)]
pub enum Picture { Loading, Ready(std::sync::Arc<Frame>), /** The graphics card has it, so its pixels aren't kept here as well. */ Drawn(std::sync::Arc<Frame>), /** And when that was, as it may work later. */ Failed(u64) }

/// A picture that couldn't be loaded is asked for again after this many milliseconds.
pub const RETRY_MS: u64 = 5 * 60_000;

/// One of the account's sessions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device { pub id: String, pub name: String, pub seen_ms: u64, pub address: String, pub verified: bool, pub current: bool }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found { pub room: String, pub event_id: String, pub sender: String, pub time_ms: u64, pub text: String }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Search { pub query: String, pub results: Vec<Found>, pub running: bool }

/// A conversation started below a message.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThreadRow { pub root: String, pub sender: String, pub text: String, pub time_ms: u64, pub replies: u64 }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Widget { pub id: String, pub name: String, pub url: String, pub kind: String, /** Whether it is ready as soon as its page has loaded. */ pub wait_for_load: bool }

/// What the room settings show; loaded when they are opened.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    pub room: String, pub version: String, pub join: String, pub history: String, pub published: bool,
    pub main_alias: Option<String>, pub aliases: Vec<String>, pub banned: Vec<MemberRow>, pub knocking: Vec<MemberRow>,
    /// Power needed for each action, by the name it has in Matrix.
    pub levels: BTreeMap<String, i64>, pub mine: i64, pub widgets: Vec<Widget>, pub parents: Vec<String>, pub guests: bool,
    pub blocked_servers: Vec<String>, pub link: String,
    /// Other networks this room is connected to: which one, what the room is called there, and who does it.
    pub bridges: Vec<[String; 3]>,
    /// How long messages are kept, in milliseconds.
    pub keep_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkPreview { pub url: String, pub title: String, pub text: String, pub site: String, pub image: Option<String> }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Account {
    pub ignored: Vec<String>, pub keywords: Vec<String>, pub contacts: Vec<(String, String)>,
    /// Where the server lets people manage the account, if it does so itself.
    pub manage: Option<String>, pub rules: BTreeMap<String, bool>, pub password: bool,
    /// An address that waits for the link in its mail to be opened.
    pub new_email: Option<String>,
    /// A number that waits for the code from the text message.
    pub new_phone: Option<String>,
}

/// A sound or video being played.
#[derive(Clone, Debug, Default)]
pub struct Playback { pub source: String, pub at_ms: u64, pub length_ms: u64, pub paused: bool, pub frame: Option<std::sync::Arc<Frame>>, pub speed: f32 }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recording { pub started_ms: u64, pub levels: Vec<f32> }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sticker { pub name: String, pub source: String, pub pack: String, /** What to type for it. */ pub code: String, /** Can be sent on its own. */ pub alone: bool, /** Can stand in a text. */ pub inline: bool }

/// A widget asking what it may do in the room.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WidgetAsk { pub name: String, pub wants: Vec<String> }

/// How registering on a server works.
#[derive(Clone, Debug, PartialEq)]
pub enum SignUp { Password, Token, Terms(Vec<(String, String)>), Browser }

/// Sound and video devices, as pairs of id and name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hardware { pub microphones: Vec<(String, String)>, pub speakers: Vec<(String, String)>, pub cameras: Vec<(String, String)>, /** Empty where the desktop asks by itself. */ pub screens: Vec<(String, String)> }

/// Pictures wanted larger than this are kept apart from the small ones that messages show.
pub const LARGE: u32 = 1_000;
pub fn picture_key(source: &str, size: u32) -> std::borrow::Cow<'_, str> { if size > LARGE { format!("large:{source}").into() } else { source.into() } }

/// The step of an animated picture that is due now. It only goes on while somebody draws it.
pub type Moving = std::sync::Arc<Frame>;

/// Someone whose encryption identity is a different one than before.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changed { pub user_id: String, pub name: String, /** They had been verified, so this matters more. */ pub verified: bool }

/// A group of rooms in the list that the user made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section { pub tag: String, pub name: String }

#[derive(Clone, Debug, PartialEq)]
pub struct Sections { pub shown: bool, /** People get one of their own. */ pub people: bool, pub known: Vec<Section>, /** Their order, together with the two that always exist. */ pub order: Vec<String> }

impl Sections {
    pub const CHATS: &str = "chats";
    pub const PEOPLE: &str = "im.vector.fake.direct";
}

impl Default for Sections { fn default() -> Self { Self { shown: true, people: true, known: Vec::new(), order: vec![Self::PEOPLE.into(), Self::CHATS.into()] } } }

/// Whether pictures in rooms are shown without asking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Previews { #[default] On, /** Not in rooms that anyone can join. */ Private, Off }

/// Choices that all sessions of the account share.
#[derive(Clone, Debug, PartialEq)]
pub struct Common { pub sections: Sections, pub invites_blocked: bool, /** Whether the server can do that. */ pub can_block: bool, pub previews: Previews, pub invite_pictures: bool, /** Rooms with lists of banned people that are followed, with their names. */ pub lists: Vec<(String, String)>, pub own_list: Option<String>, pub banned: Vec<Banned> }

/// Someone, or a whole server, on a list that the user follows.
#[derive(Clone, Debug, PartialEq)]
pub struct Banned { pub what: String, pub server: bool, pub reason: String, pub list: String }

impl Banned {
    pub fn hides(&self, user: &str) -> bool { if self.server { user.split_once(':').is_some_and(|u| crate::backend::lists::fits(&self.what, u.1)) } else { crate::backend::lists::fits(&self.what, user) } }
}

/// A page of a PDF file. Without a picture it is still being drawn.
#[derive(Clone, Debug)]
pub struct Reading { pub media: Media, pub page: u32, pub pages: u32, pub picture: Option<std::sync::Arc<Frame>>, pub failed: Option<String> }

/// A poll from further back in a room.
#[derive(Clone, Debug, PartialEq)]
pub struct PastPoll { pub event_id: String, pub question: String, pub sender: String, pub time_ms: u64, pub closed: bool }

impl Default for Common { fn default() -> Self { Self { sections: Sections::default(), invites_blocked: false, can_block: false, previews: Previews::On, invite_pictures: true, lists: Vec::new(), own_list: None, banned: Vec::new() } } }

/// Everything the interface draws from.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub screen: Screen,
    pub connection: Connection,
    pub me: Profile,
    pub rooms: Vec<RoomRow>,
    /// Space id to the ids of the rooms below it.
    pub space_children: BTreeMap<String, Vec<String>>,
    pub timeline: Timeline,
    pub thread: Option<(String, Timeline)>,
    /// In any room, oldest first.
    pub uploads: Vec<Upload>,
    pub members: Vec<MemberRow>,
    pub error: Option<String>,
    pub busy: bool,
    /// Whether the window has the user's attention.
    pub focused: bool,
    pub call: Option<Call>,
    /// This session is trusted by the account's other ones.
    pub verified: bool,
    /// It certainly isn't; until the keys were looked up, neither is known.
    pub unverified: bool,
    pub recovery: Recovery,
    /// Shown once, right after it was made.
    pub new_recovery_key: Option<String>,
    pub verify: Option<Verify>,
    pub link: Option<Link>,
    pub directory: Vec<Listed>,
    pub ringing: Option<Ring>,
    pub pictures: BTreeMap<String, Picture>,
    /// A PDF file that is open.
    pub reading: Option<Reading>,
    /// Polls of a room, and whether the search for more goes on.
    pub polls: Option<(String, Vec<PastPoll>, bool)>,
    /// Whoever should be invited to a room, though the server knows nobody of that name.
    pub unsure: Option<(String, String)>,
    /// Time zones that people told.
    pub zones: BTreeMap<String, String>,
    /// A newer version and its page.
    pub update: Option<(String, String)>,
    /// Something finished; shown until dismissed.
    pub notice: Option<String>,
    pub devices: Vec<Device>,
    pub search: Search,
    pub threads: Vec<ThreadRow>,
    /// Unread ones of all rooms.
    pub fresh_threads: Vec<FreshThread>,
    pub preview: Preview,
    /// The pinned messages, or the surroundings of an older one.
    pub pinned: Vec<Row>,
    pub details: Details,
    pub links: BTreeMap<String, Option<LinkPreview>>,
    pub account: Account,
    pub playback: Option<Playback>,
    pub recording: Option<Recording>,
    pub stickers: Vec<Sticker>,
    pub recent_emoji: Vec<String>,
    pub sign_up: Option<SignUp>,
    pub people_found: Vec<MemberRow>,
    /// Source of an event, or room state, for developers.
    pub raw: Option<(String, String)>,
    pub widget_ask: Option<WidgetAsk>,
    /// Only holds people whose server tells.
    pub presence: BTreeMap<String, Presence>,
    /// People whose keys were compared with ours.
    pub trusted: std::collections::BTreeSet<String>,
    /// Calls of the open room, by the event that announced them.
    pub calls: BTreeMap<String, PastCall>,
    pub space_rooms: Vec<Listed>,
    pub settings: crate::settings::Settings,
    pub common: Common,
    /// The section of each room that is in one.
    pub tags: BTreeMap<String, String>,
    pub hardware: Hardware,
    /// Text for the clipboard, which only the window can reach.
    pub copy: Option<String>,
    /// Asked for from outside the window, such as by the tray or a link.
    pub ask: Option<Ask>,
    /// People in the open room whose identity changed.
    pub changed: Vec<Changed>,
    /// Sessions of this account that appeared while this one was running.
    pub new_devices: Vec<Device>,
    /// Earlier versions of a message, oldest first.
    pub history: Option<Vec<(u64, String)>>,
    /// The server wants the password again before it goes on with this session.
    pub locked: bool,
    /// Animated pictures that are being looked at. Some turned out not to move.
    pub moving: Vec<(String, Option<Moving>)>,
}

impl State {
    /// Lets go of the pixels of pictures that the window has handed to the graphics card.
    pub fn release(&mut self, keys: &[String]) {
        for key in keys { if let Some(picture) = self.pictures.get_mut(key) && let Picture::Ready(frame) = picture {
            let left = Frame::new(frame.serial, frame.width, frame.height, Vec::new());
            left.touch(frame.used());
            *picture = Picture::Drawn(std::sync::Arc::new(left));
        } }
    }

    /// Nothing is sent to an encrypted room while somebody that was verified has a new identity.
    pub fn blocked(&self) -> bool { self.changed.iter().any(|c| c.verified) && self.rooms.iter().any(|r| r.id == self.timeline.room && r.encrypted) }

    /// Strangers choose the pictures of rooms they invite people to.
    pub fn face<'a>(&self, room: &'a RoomRow) -> Option<&'a str> { room.avatar.as_deref().or(room.other.as_deref()).filter(|_| room.membership != Membership::Invited || self.common.invite_pictures) }

    /// Whether pictures in the open room are fetched without asking.
    pub fn eager(&self) -> bool {
        self.settings.load_pictures && match self.common.previews { Previews::On => true, Previews::Off => false, Previews::Private => !self.rooms.iter().any(|r| r.id == self.timeline.room && r.public) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask { Show, Quit, Link(String) }


/// One decoded picture, RGBA.
pub struct Frame { pub serial: u64, pub width: u32, pub height: u32, pub pixels: Vec<u8>, /** When it was last drawn. */ used: std::sync::atomic::AtomicU64 }

/// Milliseconds since 1970.
pub fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64) }

impl Frame {
    pub fn new(serial: u64, width: u32, height: u32, pixels: Vec<u8>) -> Self { Self { serial, width, height, pixels, used: now_ms().into() } }
    pub fn touch(&self, now: u64) { self.used.store(now, std::sync::atomic::Ordering::Relaxed); }
    pub fn used(&self) -> u64 { self.used.load(std::sync::atomic::Ordering::Relaxed) }
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Frame({}x{} #{})", self.width, self.height, self.serial) }
}

#[derive(Clone, Debug, Default)]
pub struct Caller {
    pub user_id: String, pub device_id: String,
    /// False until their media connection exists, not just their membership.
    pub connected: bool,
    pub speaking: bool, pub muted: bool, pub hand: bool,
    /// When the hand went up, as far as we know.
    pub hand_since: u64,
    /// Shown for a few seconds.
    pub reaction: Option<String>,
    /// Their media was decrypted at least once.
    pub heard: bool,
    /// They send something without encryption in an encrypted call, which isn't played.
    pub open: bool,
    /// Not played here because the user wants it so.
    pub silenced: bool,
    /// How loud they are played here, in percent. Zero stands for unchanged, like 100.
    pub loudness: u32,
    /// Their media arrives but cannot be decrypted (yet).
    pub locked: bool,
    pub video: Option<std::sync::Arc<Frame>>,
    pub screen: Option<std::sync::Arc<Frame>>,
    /// They share a screen, which the user doesn't want to see.
    pub hidden: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Call { pub room: String, /** Between two people, without a call service. */ pub direct: bool, pub microphones: Vec<(String, String)>, pub speakers: Vec<(String, String)>, pub cameras: Vec<(String, String)>, pub screens: Vec<(String, String)>, pub connected: bool, pub mic: bool, pub camera: bool, pub sharing: bool, /** Nobody is heard here for now. */ pub deaf: bool, /** We made the other one wait. */ pub held: bool, /** The other one makes us wait. */ pub waiting: bool, pub encrypted: bool, pub people: Vec<Caller> }
