//! The icons of Element, from its design system Compound. They are letters of a font that `assets/icons.py` makes, so they
//! are sharp in any size and are drawn together with the text.
use egui::{Align2, Color32, FontFamily, FontId, Painter, Rect, pos2, vec2};

/// The number is the letter in the font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum Icon {
    Alert = 0xe03d,
    ArrowDown = 0xe002,
    ArrowUp = 0xe005,
    Attach = 0xe009,
    Back = 0xe01d,
    Bell = 0xe088,
    BellOffSolid = 0xe08a,
    BellSolid = 0xe08b,
    Block = 0xe00d,
    Camera = 0xe0ca,
    Chat = 0xe015,
    ChatSolid = 0xe018,
    Check = 0xe019,
    CheckCircle = 0xe01a,
    Close = 0xe022,
    Copy = 0xe02b,
    Devices = 0xe030,
    Down = 0xe01c,
    Download = 0xe033,
    Edit = 0xe038,
    Emoji = 0xe0a3,
    Explore = 0xe042,
    Export = 0xe043,
    Extensions = 0xe044,
    Eye = 0xe0e7,
    EyeOff = 0xe0e6,
    File = 0xe049,
    Forward = 0xe04e,
    FullScreen = 0xe04f,
    FullScreenExit = 0xe03f,
    Grid = 0xe050,
    Group = 0xe051,
    Hand = 0xe0a1,
    HangUp = 0xe03c,
    Help = 0xe056,
    Home = 0xe05a,
    Image = 0xe05e,
    Info = 0xe062,
    InfoSolid = 0xe063,
    Key = 0xe066,
    Keyboard = 0xe06a,
    Labs = 0xe06b,
    Leave = 0xe06c,
    Link = 0xe06f,
    Location = 0xe076,
    Lock = 0xe078,
    LockOff = 0xe079,
    LockSolid = 0xe07a,
    MailSolid = 0xe03b,
    MarkRead = 0xe07c,
    MarkUnread = 0xe07d,
    Mention = 0xe080,
    Mic = 0xe085,
    MicOff = 0xe083,
    More = 0xe08d,
    Pause = 0xe090,
    People = 0xe0db,
    Person = 0xe0d8,
    PersonAdd = 0xe0d9,
    Pin = 0xe091,
    PinSolid = 0xe092,
    Play = 0xe094,
    Plus = 0xe095,
    Poll = 0xe096,
    PollEnd = 0xe097,
    PopIn = 0xe098,
    PopOut = 0xe099,
    Preferences = 0xe09a,
    Public = 0xe09e,
    React = 0xe0a4,
    Reply = 0xe0a9,
    Restart = 0xe0aa,
    Right = 0xe01e,
    Room = 0xe0ab,
    Screen = 0xe0ba,
    Search = 0xe0b0,
    Section = 0xe0b1,
    Send = 0xe0b3,
    Settings = 0xe0b4,
    SettingsSolid = 0xe0b5,
    Share = 0xe0b6,
    Shield = 0xe0bb,
    Sidebar = 0xe0bc,
    Spotlight = 0xe0c3,
    Star = 0xe046,
    Threads = 0xe0cd,
    ThreadsSolid = 0xe0ce,
    Time = 0xe0cf,
    Trash = 0xe02e,
    Up = 0xe01f,
    Verified = 0xe0de,
    Video = 0xe0e5,
    VideoDeclined = 0xe0e0,
    VideoMissed = 0xe0e1,
    VideoOff = 0xe0e3,
    VideoOutline = 0xe0df,
    Voice = 0xe0ec,
    VoiceDeclined = 0xe0e9,
    VoiceMissed = 0xe0ea,
    VolumeOff = 0xe0ee,
    VolumeOn = 0xe0f0,
}

impl Icon {
    pub(super) fn letter(self) -> char { char::from_u32(self as u32).unwrap_or(' ') }
}

pub(super) fn family() -> FontFamily { FontFamily::Name("icons".into()) }

pub(super) fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    painter.text(rect.center(), Align2::CENTER_CENTER, icon.letter(), FontId::new(rect.width().min(rect.height()), family()), color);
}

/// For people whose keys are known to be theirs.
pub(super) fn badge(painter: &Painter, rect: Rect, fill: Color32) { paint(painter, rect, Icon::Verified, fill); }

/// Where a small icon goes that stands in the middle of `rect`.
pub(super) fn within(rect: Rect, side: f32) -> Rect { Rect::from_center_size(rect.center(), vec2(side, side)) }

/// Where the icon in front of a row's text goes.
pub(super) fn before(rect: Rect) -> Rect { Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), vec2(20.0, 20.0)) }
