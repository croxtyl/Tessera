//! The conversation: messages and what is attached to them.
use super::*;
use crate::{backend::{Order, compose, rooms}, settings::Layout as Style};

/// What drawing a message can read and change.
pub(super) struct Desk<'a, 'b> {
    pub pics: &'a mut Pictures<'b>, pub out: &'a mut Vec<Command>, pub composer: &'a mut Composer, pub dialog: &'a mut Dialog,
    /// A link that was clicked, to be followed once drawing is done.
    pub link: &'a mut Option<String>, pub thread: bool,
}

/// The message whose buttons are shown.
#[derive(Clone, Copy)]
struct Held { row: egui::Id, bar: Rect, /** A menu of it is open. */ open: bool, /** All buttons, not only the usual ones. */ all: bool, frame: u64 }

/// What the buttons on a message do.
#[derive(Clone, Copy, PartialEq)]
enum Quick { React, Reply, Thread, Edit, Save, Forward, Text, Link, Pin, Delete, More }

/// A row as it was last drawn.
#[derive(Clone, Copy)]
struct Kept { height: f32, turn: u32, /** Without its sender above it, as it goes on from the message before. */ follows: bool, /** How far it was from the start of the conversation when it was in sight, and in which pass. */ top: f32, seen: u64 }

/// How tall rows were when they were last drawn, as what is out of sight only has to keep its place. And what is being
/// read, which stays where it is, whatever comes, goes or changes its size above it.
#[derive(Default)]
struct Heights {
    looks: (u32, bool, u32, Style, bool), turn: u32, of: std::collections::HashMap<String, Kept>, pass: u64,
    /// Whether the newest message was in view, which then stays there.
    follows: bool, /** All of it fits into the window, when there are so many rows. */ short: Option<usize>,
    /// The rows of this pass: which one, whether it stands for several notes, and from where to where it goes.
    spots: Vec<(usize, bool, f32, f32)>,
    /// The first messages in sight, and how far below the edge they were.
    reading: Vec<(String, f32)>, lost: Option<Lost>, /** For so many passes the view doesn't follow the newest message. */ loose: u8,
    /// Where the next pass has to scroll to.
    goal: Option<f32>,
}

/// Messages that were being read when the SDK let go of them, as it does with all but the newest after a gap in the sync.
/// They are loaded again to go on from there.
struct Lost { rows: Vec<(String, f32)>, since: f64, asked: Option<usize> }

/// What a row is remembered by. The key alone starts anew each time a room is opened.
fn mark_of(m: &Message, several: bool) -> std::borrow::Cow<'_, str> {
    let id = m.event_id.as_deref().unwrap_or(&m.key);
    if several { format!("notes:{id}").into() } else { id.into() }
}

/// Rows this far outside the window are drawn as well, so that scrolling doesn't show gaps.
const MARGIN: f32 = 500.0;
/// Messages that are gone are looked for so many seconds.
const SEARCH: f64 = 15.0;
/// So many rows out of sight are measured again per picture after the window changed its width.
const AGAIN: usize = 60;
/// Messages begin this far from the edge. In front of them are the faces and the time.
const GUTTER: f32 = 82.0;
/// The same where the names stand in front as well.
const NAMES: f32 = 190.0;

/// Returns whether the newest message is in view.
pub(super) fn timeline(ui: &mut Ui, view: &Timeline, desk: &mut Desk) -> bool {
    let p = palette(ui.ctx());
    let settings = &desk.pics.state.settings;
    let target = view.focus.clone();
    let jumped = egui::Id::unique(("jumped", &view.room, &view.focus));
    let heights = ui.data_mut(|d| d.get_temp_mut_or_default::<std::sync::Arc<std::sync::Mutex<Heights>>>(egui::Id::unique(("heights", &view.room, desk.thread, &view.focus))).clone());
    let mut heights = heights.lock().unwrap();
    let (pass, now) = (ui.ctx().cumulative_pass_nr(), ui.input(|i| i.time));
    // Something else was shown in between.
    if std::mem::replace(&mut heights.pass, pass) + 1 != pass { (heights.lost, heights.goal, heights.follows) = (None, None, true); heights.reading.clear(); }
    heights.spots.clear();
    heights.loose = heights.loose.saturating_sub(1);
    let scrolls = ui.input(|i| i.smooth_scroll_delta().y != 0.0) && ui.rect_contains_pointer(ui.max_rect());
    // How far down the row went that was at the upper edge, where those are now that were lost, and whether the view goes somewhere anyway.
    let (mut moved, mut found, mut led) = (None::<f32>, None::<(f32, f32)>, false);
    let newest = view.rows.iter().rposition(|r| matches!(r, Row::Message(_)));
    let down = egui::Id::unique(("down", desk.thread));
    // What the user just sent comes into sight, wherever they were reading. Its height is only right once it was drawn.
    let last = newest.and_then(|n| if let Row::Message(m) = &view.rows[n] { Some(m) } else { None });
    let mut sent = 0u8;
    if let Some(last) = last.filter(|_| view.focus.is_none()) {
        let id = egui::Id::unique(("newest", &view.room, desk.thread));
        let (known, left) = ui.data(|d| d.get_temp::<(String, u8)>(id)).unwrap_or_else(|| (last.key.clone(), 0));
        // A quick server has it before it was ever drawn as being on its way.
        let ours = last.delivery == Delivery::Sending || ui.data(|d| d.get_temp::<f64>(egui::Id::unique(("sent", desk.thread)))).is_some_and(|at| ui.input(|i| i.time) - at < 10.0);
        sent = if known != last.key && last.mine && ours && settings.view.newest_after_sending { 3 } else { left };
        ui.data_mut(|d| d.insert_temp(id, (last.key.clone(), sent.saturating_sub(1))));
    }
    let root = desk.pics.state.thread.as_ref().filter(|_| desk.thread).map(|t| t.0.as_str());
    let uploads: Vec<&Upload> = desk.pics.state.uploads.iter().filter(|u| u.room == view.room && u.thread.as_deref() == root && view.focus.is_none()).collect();
    if let Some(newest) = uploads.last() {
        let id = egui::Id::unique(("newest upload", &view.room, desk.thread));
        let (known, left) = ui.data(|d| d.get_temp::<(u64, u8)>(id)).unwrap_or_default();
        let left = if known != newest.id && settings.view.newest_after_sending { 3 } else { left };
        sent = sent.max(left);
        ui.data_mut(|d| d.insert_temp(id, (newest.id, left.saturating_sub(1))));
    }
    // Below the main conversation there is a line for who is typing.
    let below = if desk.thread || !settings.view.typing { 14 } else { 2 };
    let mut area = ScrollArea::vertical().id_salt((&view.room, desk.thread, &view.focus)).auto_shrink(false).stick_to_bottom(view.focus.is_none() && heights.loose == 0);
    if let Some(goal) = heights.goal.take() { area = area.vertical_scroll_offset(goal); }
    let area = area.show(ui, |ui| {
        let origin = ui.cursor().top();
        Frame::new().inner_margin(Margin { left: 0, right: 8, top: 10, bottom: below }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if view.loading { ui.vertical_centered(spinner); }
            else if !view.at_start {
                let button = ui.vertical_centered(|ui| ui.button(t("Load older messages"))).inner;
                // Whoever gets here may want more without asking, and what doesn't fill the window is too little for anybody.
                // Asked by itself once for each part, so nothing goes on forever.
                let asked = egui::Id::unique(("asked", &view.room, desk.thread, &view.focus));
                let up = settings.view.older_by_itself && ui.is_rect_visible(button.rect) && ui.input(|i| i.smooth_scroll_delta().y > 0.0);
                let far = (up || heights.short == Some(view.rows.len())) && ui.data(|d| d.get_temp::<usize>(asked)) != Some(view.rows.len());
                if far { ui.data_mut(|d| d.insert_temp(asked, view.rows.len())); }
                if button.clicked() || far { desk.out.push(Command::LoadOlder { thread: desk.thread }); }
            }
            let looks = (ui.available_width() as u32, settings.compact, (ui.ctx().pixels_per_point() * 100.0) as u32, settings.view.layout, settings.view.large_pictures);
            if heights.looks != looks { heights.looks = looks; heights.turn = heights.turn.wrapping_add(1); }
            if heights.of.len() > view.rows.len() * 2 + 500 { heights.of.retain(|_, k| k.seen + 1 >= pass); }
            let (turn, mut again) = (heights.turn, AGAIN);
            let sight = ui.clip_rect().y_range().expand(MARGIN);
            let mut previous: Option<&Message> = None;
            let (mut closed, mut grouped) = (0, 0);
            for (n, row) in view.rows.iter().enumerate() {
                if n < closed { continue; }
                // Many small notes in a row become one, which can be opened.
                if n >= grouped && matches!(row, Row::Message(m) if m.note.is_some()) {
                    grouped = n + notes::run(&view.rows[n..]);
                    let notes: Vec<&Message> = view.rows[n..grouped].iter().filter_map(|r| match r { Row::Message(m) if !left_out(settings, m) && !expired(view, m) => Some(&**m), _ => None }).collect();
                    let wanted = target.is_some() && notes.iter().any(|m| m.event_id == target);
                    if notes.len() > 2 && !wanted {
                        previous = None;
                        let top = ui.cursor().top();
                        if let Some(kept) = heights.of.get(&*mark_of(notes[0], true)).filter(|k| k.seen + 1 == pass) { moved.get_or_insert(top - origin - kept.top); }
                        let open = summary(ui, &notes, desk);
                        // The first one that isn't left out.
                        let at = (n..grouped).find(|i| matches!(&view.rows[*i], Row::Message(m) if std::ptr::eq(&**m, notes[0]))).unwrap_or(n);
                        heights.spots.push((at, true, top, ui.cursor().top()));
                        if !open { closed = grouped; continue; }
                    }
                }
                match row {
                    Row::Start => beginning(ui, desk),
                    Row::Day(ms) => { divider(ui, &day_name(*ms), p.text); previous = None; }
                    Row::Unread => { fresh(ui); previous = None; }
                    Row::Message(m) => {
                        if left_out(settings, m) || expired(view, m) { continue; }
                        let follows = previous.is_some_and(|q| q.sender == m.sender && m.time_ms.saturating_sub(q.time_ms) < 300_000 && !matches!(q.body, Body::Status(_) | Body::Call { .. }) && m.reply.is_none());
                        previous = Some(m);
                        let jump = target.is_some() && m.event_id == target && !ui.data(|d| d.get_temp::<bool>(jumped).unwrap_or(false));
                        let top = ui.cursor().top();
                        let known = heights.of.get(&*mark_of(m, false)).copied();
                        let seen = known.filter(|k| k.seen + 1 == pass);
                        if found.is_none() && let Some(lost) = &heights.lost && let Some(row) = lost.rows.iter().find(|r| m.event_id.as_ref() == Some(&r.0)) { found = Some((top, row.1)); }
                        let away = known.is_some_and(|k| !sight.intersects(egui::Rangef::new(top, top + k.height)));
                        // With older ones above it, it may lose its sender. Then its text has to stay and not its upper edge.
                        let recast = seen.filter(|k| k.follows != follows && !away);
                        if recast.is_none() && let Some(kept) = seen { moved.get_or_insert(top - origin - kept.top); }
                        if away && !jump && let Some(Kept { height, turn: measured, .. }) = known {
                            if measured == turn || again == 0 { ui.allocate_space(vec2(ui.available_width(), height)); heights.spots.push((n, false, top, top + height)); continue; }
                            again -= 1;
                        }
                        // Only what is in sight asks for pictures.
                        let hidden = known.is_none() && !sight.contains(top) || away;
                        let before = desk.pics.quiet;
                        desk.pics.quiet |= hidden;
                        let drawn = ui.push_id(&m.key, |ui| message(ui, m, follows, newest == Some(n), desk));
                        desk.pics.quiet = before;
                        let height = drawn.response.rect.height();
                        if let Some(kept) = recast { moved.get_or_insert(top + height - origin - kept.top - kept.height); }
                        heights.spots.push((n, false, top, top + height));
                        match heights.of.get_mut(&*mark_of(m, false)) { Some(kept) => (kept.height, kept.turn, kept.follows) = (height, turn, follows), None => { heights.of.insert(mark_of(m, false).into_owned(), Kept { height, turn, follows, top: 0.0, seen: 0 }); } }
                        if jump {
                            led = true;
                            drawn.inner.scroll_to_me_animation(Some(Align::Center), egui::style::ScrollAnimation::none());
                            ui.data_mut(|d| d.insert_temp(jumped, true));
                        }
                    }
                }
            }
            if again == 0 { ui.ctx().request_repaint(); }
            for upload in uploads { uploading(ui, upload, desk); }
            if view.focus.is_some() && !view.loading && !view.at_end { ui.vertical_centered(|ui| if ui.button(t("Load newer messages")).clicked() { desk.out.push(Command::LoadNewer); }); }
        });
        // Up to the very end, as the view only follows new messages from there.
        let end = Rect::from_min_max(egui::pos2(ui.min_rect().left(), ui.min_rect().bottom()), ui.min_rect().left_bottom());
        if ui.data_mut(|d| d.remove_temp::<bool>(down)).is_some() { led = true; ui.scroll_to_rect(end, Some(Align::BOTTOM)); }
        if sent > 0 { ui.scroll_to_rect_animation(end, Some(Align::BOTTOM), egui::style::ScrollAnimation::none()); ui.ctx().request_repaint(); }
        origin
    });
    let origin = area.inner;
    let held = !heights.follows && !led && sent == 0;
    // Asking for it while drawing doesn't do: such a wish is dropped as soon as the wheel turns, and it does turn when older messages come.
    let by = if let Some((top, wanted)) = found { (heights.lost, heights.loose) = (None, 2); top - area.inner_rect.top() - wanted } else if held { moved.unwrap_or_default() } else { 0.0 };
    if by.abs() > 0.01 {
        // What was lost is somewhere else altogether, wherever the view has gone since.
        heights.goal = Some(if let Some((top, wanted)) = found { top - origin - wanted } else { area.state.unclamped_offset().y + by });
        // Nobody gets to see it at the wrong place.
        if by.abs() > 0.5 { ui.ctx().request_discard("something above changed"); } else { ui.ctx().request_repaint(); }
    }
    if held && moved.is_none() && found.is_none() && !heights.reading.is_empty() && !heights.spots.is_empty() { heights.lost = Some(Lost { rows: std::mem::take(&mut heights.reading), since: now, asked: None }); }
    if let Some(lost) = &mut heights.lost {
        // Whoever scrolls on in the meantime has something else in mind.
        if now - lost.since > SEARCH || scrolls && now - lost.since > 0.5 || view.at_start && lost.asked.is_some() { heights.lost = None; }
        else if !view.loading && !view.at_start && lost.asked != Some(view.rows.len()) { lost.asked = Some(view.rows.len()); desk.out.push(Command::LoadOlder { thread: desk.thread }); }
    }
    let far = area.content_size.y - area.inner_rect.height();
    // The area goes on to the new end by itself, but only after this was drawn at the old one.
    if heights.follows && by == 0.0 && (far.max(0.0) - (area.inner_rect.top() - origin)).abs() > 0.5 && area.state.unclamped_offset().y >= far - 1.0 { ui.ctx().request_discard("the end is somewhere else"); }
    if !heights.spots.is_empty() {
        see(&mut heights, view, origin, area.inner_rect.y_range(), by);
        heights.follows = view.focus.is_none() && heights.loose == 0 && area.state.unclamped_offset().y >= far - 1.0;
    } else if view.loading { heights.reading.clear(); heights.follows = true; }
    let short = (far <= 0.0 && !view.loading).then_some(view.rows.len());
    if std::mem::replace(&mut heights.short, short) != short { ui.ctx().request_repaint(); }
    let below = area.content_size.y - area.inner_rect.height() - area.state.clamped_offset().y;
    if below > 300.0 || view.focus.is_some() {
        let rect = Rect::from_center_size(area.inner_rect.right_bottom() - vec2(36.0, 32.0), vec2(38.0, 38.0));
        let button = ui.interact(rect, down.with("button"), Sense::click());
        button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Go to the newest")));
        ui.painter().circle(rect.center(), 19.0, if button.hovered() { p.raised } else { p.page }, Stroke::new(1.0, p.border));
        icon::paint(ui.painter(), icon::within(rect, 24.0), Icon::Down, p.muted);
        if button.on_hover_text(t("Go to the newest")).clicked() { if view.focus.is_some() { desk.out.push(Command::OpenRoom(view.room.clone())); } ui.data_mut(|d| d.insert_temp(down, true)); ui.ctx().request_repaint(); }
    }
    view.focus.is_none() && area.state.clamped_offset().y + area.inner_rect.height() >= area.content_size.y - 40.0
}

/// Notes which rows are in sight, once the view has moved `by` so much.
fn see(heights: &mut Heights, view: &Timeline, origin: f32, sight: egui::Rangef, by: f32) {
    let (upper, lower) = (sight.min + by, sight.max + by);
    let Heights { spots, of, reading, pass, .. } = heights;
    let shown = || spots.iter().filter(|s| s.3 > upper && s.2 < lower);
    // One that is cut off at the edge may change its size above it, so the first whole one counts.
    let whole = shown().any(|s| s.2 >= upper - 1.0);
    reading.clear();
    for (n, several, top, _) in shown().filter(|s| !whole || s.2 >= upper - 1.0) {
        let Row::Message(m) = &view.rows[*n] else { continue };
        let mark = mark_of(m, *several);
        match of.get_mut(&*mark) { Some(kept) => (kept.top, kept.seen) = (top - origin, *pass), None => { of.insert(mark.into_owned(), Kept { height: 0.0, turn: 0, follows: false, top: top - origin, seen: *pass }); } }
        if reading.len() < 5 && let Some(id) = &m.event_id { reading.push((id.clone(), top - upper)); }
    }
}

/// A file on its way, at the end of the conversation, where its message will be.
fn uploading(ui: &mut Ui, u: &Upload, desk: &mut Desk) {
    let p = palette(ui.ctx());
    let gutter = if desk.thread { 54.0 } else if desk.pics.state.settings.view.layout == Style::Irc && ui.available_width() >= 460.0 { NAMES } else { GUTTER };
    let name = if u.voice { t("Voice message") } else { &u.name };
    let part = if u.event_id.is_some() { 1.0 } else if u.total > 0 { (u.sent as f64 / u.total as f64).min(1.0) } else { 0.0 };
    let percent = format!("{:.0}%", (part * 100.0).floor());
    ui.push_id(("upload", u.id), |ui| Frame::new().inner_margin(Margin { left: 0, right: 0, top: 6, bottom: 3 }).show(ui, |ui| ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(gutter);
        Frame::new().fill(p.hover).corner_radius(8).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| ui.vertical(|ui| {
            ui.set_width((ui.available_width() - 56.0).clamp(60.0, 380.0));
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                ui.painter().circle_filled(rect.center(), 16.0, p.page);
                icon::paint(ui.painter(), icon::within(rect, 18.0), if u.error.is_some() { Icon::Alert } else if u.voice { Icon::Mic } else { Icon::File }, if u.error.is_some() { p.alert } else { p.muted });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // Nothing can be stopped any more once the server has it.
                    if u.error.is_none() && u.event_id.is_none() && icon_button(ui, Icon::Close, t("Cancel"), 32.0).clicked() { desk.out.push(Command::StopUpload(u.id)); }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(egui::Label::new(bidi::line(name)).truncate());
                        let (said, color) = if u.error.is_some() { (t("Not sent").to_owned(), p.alert) } else if part >= 1.0 { (t("Almost done…").to_owned(), p.muted) }
                            else if u.total == 0 { (format!("{}, {}", t("Preparing…"), size(u.size)), p.muted) }
                            else { (format!("{percent}, {}", tf("{} of {}", &[&size((u.size as f64 * part) as u64), &size(u.size)])), p.muted) };
                        ui.label(RichText::new(said).small().color(color));
                    });
                });
            });
            if let Some(why) = &u.error {
                ui.add(egui::Label::new(RichText::new(i18n::said(why)).small().color(p.muted)).wrap());
                ui.horizontal(|ui| {
                    if ui.small_button(t("Try again")).clicked() { desk.out.push(Command::RetryUpload(u.id)); }
                    if ui.small_button(t("Discard")).clicked() { desk.out.push(Command::StopUpload(u.id)); }
                });
                return;
            }
            let (bar, response) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, format!("{}: {percent}", tf("Uploading {}", &[name]))));
            ui.painter().rect_filled(bar, 3, p.border);
            if part > 0.0 { ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * part as f32).max(6.0), 6.0)), 3, p.accent); }
        }));
    })));
}

/// Says in one line what several notes are about. Returns whether all of them are shown.
fn summary(ui: &mut Ui, notes: &[&Message], desk: &mut Desk) -> bool {
    let p = palette(ui.ctx());
    let id = egui::Id::unique(("notes", &notes[0].key));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let (rect, whole) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    if !ui.is_rect_visible(rect) { return open; }
    let gutter = if desk.thread { 52.0 } else { GUTTER };
    let word = if open { t("collapse") } else { t("expand") };
    let end = ui.painter().layout_no_wrap(word.to_owned(), FontId::new(13.0, theme::medium_family()), p.accent);
    let spot = Rect::from_center_size(egui::pos2(rect.right() - 16.0 - end.size().x / 2.0, rect.center().y), end.size() + vec2(12.0, 10.0));
    let mut left = rect.left() + gutter;
    if !open {
        let state = desk.pics.state;
        let (people, said) = notes::told(notes, state.rooms.iter().any(|r| r.direct && r.id == state.timeline.room));
        whole.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
        let shown = people.len().min(5);
        for (i, m) in people.iter().take(shown).enumerate().rev() {
            let at = egui::pos2(left + 7.0 + 10.0 * i as f32, rect.center().y);
            ui.painter().circle_filled(at, 8.0, p.page);
            paint_avatar(ui, Rect::from_center_size(at, vec2(14.0, 14.0)), &m.user, &m.name, m.avatar.as_deref(), desk.pics);
        }
        left += 10.0 * shown as f32 + 12.0;
        line(ui, egui::pos2(left, rect.center().y), spot.left() - left - 8.0, &bidi::line(&said), FontId::proportional(13.0), p.muted);
    } else { ui.painter().hline(left..=spot.left() - 8.0, rect.center().y, Stroke::new(1.0, p.line)); }
    let button = ui.interact(spot, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, word));
    ui.painter().galley(spot.center() - end.size() / 2.0, end, p.accent);
    if button.clicked() { open = !open; ui.data_mut(|d| d.insert_temp(id, open)); }
    open
}

/// Whether the room would have thrown this away by now.
fn expired(view: &Timeline, m: &Message) -> bool { view.keep_ms.is_some_and(|keep| m.time_ms.saturating_add(keep) < now_ms()) }

/// Whether a list that the user follows tells against someone. Remembered, as these lists can be long.
fn unwanted(ui: &Ui, state: &State, user: &str) -> bool {
    let banned = &state.common.banned;
    if banned.is_empty() || user == state.me.user_id { return false; }
    let id = egui::Id::unique(("unwanted", user, banned.len()));
    if let Some(known) = ui.data(|d| d.get_temp::<bool>(id)) { return known; }
    let found = banned.iter().any(|b| b.hides(user));
    ui.data_mut(|d| d.insert_temp(id, found));
    found
}

/// Whether the user doesn't want to see messages like this one.
fn left_out(settings: &crate::settings::Settings, m: &Message) -> bool {
    match m.sort { Sort::Joins => !settings.show_joins, Sort::Picture => !settings.view.pictures, Sort::Name => !settings.view.names, Sort::Hidden => !settings.view.hidden, Sort::Usual => m.body == Body::Redacted && !settings.view.deleted }
}

/// What stands above the first message.
fn beginning(ui: &mut Ui, desk: &mut Desk) {
    let state = desk.pics.state;
    let p = palette(ui.ctx());
    let Some(room) = state.rooms.iter().find(|r| r.id == state.timeline.room).filter(|_| !desk.thread) else { return };
    Frame::new().inner_margin(Margin { left: GUTTER as i8, right: 18, top: 24, bottom: 16 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        avatar(ui, &room.id, &room.name, state.face(room), 52.0, desk.pics);
        ui.add(egui::Label::new(RichText::new(bidi::line(&room.name)).size(24.0).family(theme::bold_family())).wrap());
        if room.direct {
            ui.label(tf("This is the beginning of your direct message history with {}.", &[&bidi::line(&room.name)]));
            if room.members == 2 { ui.label(RichText::new(t("Only the two of you are in this conversation, unless either of you invites anyone to join.")).color(p.muted)); }
            return;
        }
        ui.label(tf("This is the start of {}.", &[&bidi::line(&room.name)]));
        if !room.topic.is_empty() { ui.add(egui::Label::new(RichText::new(tf("Topic: {}", &[&bidi::line(&room.topic)])).color(p.muted)).wrap()); }
        ui.add_space(4.0);
        if labelled(ui, Icon::PersonAdd, t("Invite to this room"), 0.0, true) { *desk.dialog = Dialog::Invite { room: room.id.clone(), who: String::new() }; }
    });
    if room.encrypted { ui.vertical_centered(|ui| Frame::new().fill(p.hover).corner_radius(8).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_max_width(520.0_f32.min(ui.available_width() - 48.0));
        ui.horizontal_top(|ui| {
            let (spot, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            icon::paint(ui.painter(), icon::within(spot, 20.0), Icon::LockSolid, p.muted);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(t("Encryption enabled")).family(theme::bold_family()));
                ui.add(egui::Label::new(RichText::new(t("Messages in this room are end-to-end encrypted. When people join, you can verify them in their profile, just click on their profile picture.")).small().color(p.muted)).wrap());
            });
        });
    })); ui.add_space(8.0); }
}

/// The line above what hasn't been read.
fn fresh(ui: &mut Ui) {
    let p = palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, t("Unread")));
    ui.painter().text(rect.right_bottom() - vec2(8.0, 5.0), Align2::RIGHT_BOTTOM, t("New"), FontId::new(13.5, theme::bold_family()), p.accent);
    ui.painter().hline(rect.left() + 16.0..=rect.right(), rect.bottom() - 1.0, Stroke::new(1.0, p.accent));
}

/// A small round button with text, for reactions.
fn chip(ui: &mut Ui, key: &str, count: usize, mine: bool, pics: &mut Pictures) -> egui::Response {
    let p = palette(ui.ctx());
    let look = |button: egui::Button<'static>| button.small().selected(mine).fill(if mine { p.tint } else { p.hover }).stroke(Stroke::new(1.0, if mine { p.accent } else { p.line })).corner_radius(11).min_size(vec2(0.0, 24.0));
    if key.starts_with("mxc://") && pics.state.settings.view.reaction_pictures && let Some(texture) = pics.get(ui.ctx(), key, 64) {
        let picture = egui::Image::new(egui::load::SizedTexture::new(texture.id(), texture.resolution_vec2())).fit_to_exact_size(vec2(16.0, 16.0));
        return ui.add(look(egui::Button::image_and_text(picture, RichText::new(count.to_string()).size(13.0).family(egui::FontFamily::Proportional))));
    }
    // An address says nothing to anybody.
    let key = if key.starts_with("mxc://") { t("Picture") } else { key };
    let mut text = egui::text::LayoutJob::default();
    for (part, family) in [(key.to_owned(), theme::face_family(key)), (format!(" {count}"), egui::FontFamily::Proportional)] {
        text.append(&part, 0.0, egui::TextFormat::simple(FontId::new(13.0, family), p.text));
    }
    ui.add(look(egui::Button::new(text)))
}

/// The faces of those who have read up to here, at the end of the line.
fn readers(ui: &Ui, m: &Message, last: bool, area: Rect, pics: &mut Pictures) {
    // Own messages show that they are on their way, and the newest one that it got there.
    if m.mine && m.read_by.is_empty() && (m.delivery == Delivery::Sending || last && m.delivery == Delivery::Sent) {
        let p = palette(ui.ctx());
        let sent = m.delivery == Delivery::Sent;
        let spot = Rect::from_min_size(area.right_bottom() - vec2(22.0, 21.0), vec2(16.0, 16.0));
        if sent { icon::paint(ui.painter(), spot, Icon::CheckCircle, p.muted); } else { ui.painter().circle_stroke(spot.center(), 6.5, Stroke::new(1.2, p.muted)); }
        let label = if sent { t("Your message was sent") } else { t("Sending…") };
        let hover = ui.interact(spot, ui.scope_id().with(("sent", &m.key)), Sense::hover());
        hover.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, label));
        hover.on_hover_text(label);
        return;
    }
    if m.read_by.is_empty() || !pics.state.settings.view.readers { return; }
    let p = palette(ui.ctx());
    let shown = m.read_by.len().min(3);
    let spot = Rect::from_min_size(egui::pos2(area.right() - 12.0 - 10.0 * shown as f32, area.bottom() - 20.0), vec2(10.0 * shown as f32 + 8.0, 16.0));
    for (i, user) in m.read_by.iter().take(shown).enumerate().rev() {
        let member = pics.state.members.iter().find(|m| m.user_id == *user);
        let at = egui::pos2(spot.right() - 8.0 - 10.0 * i as f32, spot.center().y);
        ui.painter().circle_filled(at, 8.0, p.page);
        paint_avatar(ui, Rect::from_center_size(at, vec2(14.0, 14.0)), user, member.map_or(user.as_str(), |m| &m.name), member.and_then(|m| m.avatar.as_deref()), pics);
    }
    let seen = tf("Seen by {}", &[&m.read_by.len().to_string()]);
    let hover = ui.interact(spot, ui.scope_id().with(("readers", &m.key)), Sense::hover());
    hover.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &seen));
    hover.on_hover_text(format!("{seen}\n{}", m.read_by.iter().map(|u| named(pics.state, u)).collect::<Vec<_>>().join("\n")));
}

pub(super) fn message(ui: &mut Ui, m: &Message, follows: bool, last: bool, desk: &mut Desk) -> egui::Response {
    let p = palette(ui.ctx());
    let settings = &desk.pics.state.settings;
    let (compact, thread) = (settings.compact, desk.thread);
    // There is no room for names at the side in a narrow window.
    let style = if settings.view.layout == Style::Irc && ui.available_width() < 460.0 { Style::Modern } else { settings.view.layout };
    let gutter = if style == Style::Irc { NAMES } else if thread { 54.0 } else { GUTTER };
    if let Body::Status(text) = &m.body {
        return ui.scope(|ui| { ui.spacing_mut().interact_size.y = 24.0; ui.horizontal(|ui| {
            ui.add_space(gutter);
            let face = Rect::from_center_size(egui::pos2(ui.max_rect().left() + gutter - 14.0, ui.max_rect().center().y), vec2(14.0, 14.0));
            paint_avatar(ui, face, &m.sender, &m.sender_name, m.sender_avatar.as_deref(), desk.pics);
            ui.add(egui::Label::new(RichText::new(text).small().color(p.muted)).truncate()).on_hover_text(clock(m.time_ms));
        }) }).response;
    }
    if let Body::Call { video } = m.body { return call(ui, m, video, gutter, desk); }
    let shown = egui::Id::unique(("shown-anyway", &m.key));
    if unwanted(ui, desk.pics.state, &m.sender) && !ui.data(|d| d.get_temp::<bool>(shown).unwrap_or(false)) {
        return ui.horizontal(|ui| {
            ui.add_space(gutter);
            ui.label(RichText::new(t("Hidden, as a list you follow bans the sender.")).small().color(p.muted)).on_hover_text(&m.sender);
            if ui.small_button(t("Show anyway")).clicked() { ui.data_mut(|d| d.insert_temp(shown, true)); }
        }).response;
    }
    let target = desk.pics.state.timeline.focus.is_some() && m.event_id == desk.pics.state.timeline.focus;
    let back = ui.painter().add(egui::Shape::Noop);
    let mut top = 0.0;
    let (bubble, irc) = (style == Style::Bubbles, style == Style::Irc);
    let own = bubble && m.mine;
    // How wide a bubble has become is only known once it was drawn.
    let kept = egui::Id::unique(("bubble", &m.key, thread));
    let known = ui.data(|d| d.get_temp::<f32>(kept));
    // Beside the message, where it takes no room: between the time and the text, or on the free side of a bubble.
    let mut doubt = 0.0;
    let above = if irc { 1 } else if follows { if bubble { 10 } else { 0 } } else if compact { 4 } else { 14 };
    // Sensed underneath its contents, so links and buttons in it get their clicks.
    let response = ui.scope_builder(egui::UiBuilder::new().sense(Sense::click()), |ui| Frame::new().inner_margin(Margin { left: 0, right: 0, top: above, bottom: if bubble { 5 } else { 0 } }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let corner = ui.max_rect().min;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let room = (ui.available_width() - gutter - 44.0).max(60.0);
            let most = if bubble { (room * 0.8).clamp(60.0, 640.0) } else { room };
            ui.add_space(if own { gutter + room - known.unwrap_or(most) } else { gutter });
            let skin = ui.painter().add(egui::Shape::Noop);
            let drawn = ui.vertical(|ui| {
                if own && known.is_none() { ui.set_opacity(0.0); }
                if bubble { ui.set_max_width(most); } else { ui.set_width(room); }
                ui.spacing_mut().item_spacing = vec2(8.0, 3.0);
                ui.spacing_mut().interact_size.y = 20.0;
                if !follows && !irc && !own { ui.horizontal(|ui| {
                    let color = theme::tile(&m.sender, ui.visuals().dark_mode).1;
                    let good = desk.pics.state.trusted.contains(&m.sender);
                    let label = egui::Label::new(RichText::new(bidi::line(&m.sender_name)).family(theme::bold_family()).color(color)).truncate().sense(Sense::click());
                    let name = ui.scope(|ui| { ui.set_max_width((ui.available_width() - if good { 22.0 } else { 0.0 }).max(20.0)); ui.add(label) }).inner.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if name.on_hover_text(format!("{}\n{} {}", m.sender, day(m.time_ms), clock(m.time_ms))).clicked() { *desk.dialog = Dialog::Person(m.sender.clone()); }
                    if good { { let (spot, _) = ui.allocate_exact_size(vec2(14.0, 20.0), Sense::hover()); mark_trusted(ui, Rect::from_center_size(spot.center(), vec2(14.0, 14.0)), ui.scope_id()); } }
                }); }
                top = ui.cursor().top();
                ui.add_space(1.0);
                if let Some(r) = &m.reply {
                    let color = if r.sender.is_empty() { p.border } else { theme::tile(&r.sender, ui.visuals().dark_mode).1 };
                    let quote = Frame::new().inner_margin(Margin { left: 12, right: 4, top: 1, bottom: 1 }).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        if r.sender.is_empty() { ui.label(RichText::new(t("Reply to an earlier message")).small().color(p.muted)); return; }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if let Some(from) = desk.pics.state.members.iter().find(|m| m.user_id == r.sender || m.name == r.sender) { avatar(ui, &from.user_id, &from.name, from.avatar.as_deref(), 16.0, desk.pics); }
                            ui.add(egui::Label::new(RichText::new(bidi::line(&r.sender)).size(13.0).family(theme::bold_family()).color(color)).truncate());
                        });
                        ui.add(egui::Label::new(RichText::new(bidi::line(r.text.lines().next().unwrap_or_default())).size(14.0).color(p.muted)).truncate());
                    }).response.interact(Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().vline(quote.rect.left() + 1.0, quote.rect.y_range(), Stroke::new(2.0, color));
                    ui.add_space(3.0);
                    if quote.clicked() { desk.out.push(Command::OpenAt { room: desk.pics.state.timeline.room.clone(), event_id: r.event_id.clone() }); }
                }
                content(ui, m, desk);
                if m.edited || m.delivery == Delivery::Failed { ui.horizontal_wrapped(|ui| {
                    if m.edited {
                        let edited = ui.add(egui::Label::new(RichText::new(format!("({})", t("Edited").to_lowercase())).size(12.0).color(p.muted)).sense(Sense::click())).on_hover_text(t("Show earlier versions")).on_hover_cursor(egui::CursorIcon::PointingHand);
                        if edited.clicked() && let Some(id) = &m.event_id { desk.out.push(Command::ShowHistory(id.clone())); }
                    }
                    match m.delivery {
                        Delivery::Sent | Delivery::Sending => {}
                        Delivery::Failed => {
                            ui.label(RichText::new(t("Not sent")).small().color(p.alert));
                            if ui.small_button(t("Try again")).clicked() { desk.out.push(Command::Compose { action: compose::Action::Retry, reply_to: None, thread }); }
                            if ui.small_button(t("Discard")).clicked() { desk.out.push(Command::Compose { action: compose::Action::GiveUp(m.key.clone()), reply_to: None, thread }); }
                        }
                    }
                }); }
                if !m.reactions.is_empty() { ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    for r in &m.reactions {
                        let chip = chip(ui, &r.key, r.count, r.mine, desk.pics).on_hover_text(r.who.iter().map(|u| named(desk.pics.state, u)).collect::<Vec<_>>().join("\n"));
                        if let (true, Some(id)) = (chip.clicked(), &m.event_id) { desk.out.push(Command::React { event_id: id.clone(), key: r.key.clone(), thread }); }
                    }
                    if let Some(id) = &m.event_id {
                        let (rect, add) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                        add.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Add reaction")));
                        icon::paint(ui.painter(), icon::within(rect, 20.0), Icon::React, if add.hovered() || add.has_focus() { p.text } else { p.faint });
                        reactions(&add, id, thread, desk);
                        add.on_hover_text(t("Add reaction"));
                    }
                }); }
                if m.thread_replies > 0 && !thread {
                    let text = format!("{} {}", m.thread_replies, if m.thread_replies == 1 { t("reply in thread") } else { t("replies in thread") });
                    ui.add_space(3.0);
                    let (rect, summary) = ui.allocate_exact_size(vec2(280.0_f32.min(ui.available_width()), 40.0), Sense::click());
                    summary.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &text));
                    ui.painter().rect_filled(rect, 8, if summary.hovered() || summary.has_focus() { p.raised } else { p.hover });
                    icon::paint(ui.painter(), Rect::from_center_size(rect.left_center() + vec2(22.0, 0.0), vec2(20.0, 20.0)), Icon::ThreadsSolid, p.muted);
                    line(ui, rect.left_center() + vec2(42.0, 0.0), rect.width() - 54.0, &text, FontId::new(13.0, theme::bold_family()), p.muted);
                    let summary = summary.on_hover_cursor(egui::CursorIcon::PointingHand);
                    if summary.clicked() && let Some(id) = &m.event_id { desk.out.push(Command::OpenThread(id.clone())); }
                }
                ui.add_space(3.0);
            }).response.rect;
            doubt = if !bubble { corner.x + gutter - 10.0 } else if own { drawn.left() - 24.0 } else { drawn.right() + 24.0 };
            if bubble {
                ui.painter().set(skin, egui::Shape::rect_filled(drawn.expand2(vec2(12.0, 5.0)), 14, if m.highlighted { p.tint } else if own { p.tint.lerp_to_gamma(p.raised, 0.35) } else { p.raised }));
                if known.is_none_or(|k| (k - drawn.width()).abs() > 0.5) { ui.data_mut(|d| d.insert_temp(kept, drawn.width())); if own { ui.ctx().request_repaint(); } }
            }
        });
        if irc {
            let color = theme::tile(&m.sender, ui.visuals().dark_mode).1;
            let rect = Rect::from_min_max(egui::pos2(corner.x + 52.0, top), egui::pos2(corner.x + NAMES - 12.0, top + 20.0));
            let name = ui.interact(rect, ui.scope_id().with("name"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&m.sender);
            name.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &m.sender_name));
            let mut job = egui::text::LayoutJob::simple_singleline(bidi::line(&m.sender_name).into_owned(), FontId::new(14.0, theme::bold_family()), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
            let good = desk.pics.state.trusted.contains(&m.sender);
            if good { job.wrap.max_width -= 18.0; }
            let galley = ui.painter().layout_job(job);
            let start = rect.right() - galley.size().x;
            ui.painter().galley(egui::pos2(start, rect.top() + 1.0), galley, color);
            if good { icon::badge(ui.painter(), Rect::from_center_size(egui::pos2(start - 10.0, rect.center().y), vec2(14.0, 14.0)), p.good); }
            if name.clicked() { *desk.dialog = Dialog::Person(m.sender.clone()); }
        } else if !follows && !own {
            let (side, x) = if thread { (28.0, 12.0) } else { (30.0, 27.0) };
            let rect = Rect::from_min_size(corner + vec2(x, 3.0), vec2(side, side));
            paint_avatar(ui, rect, &m.sender, &m.sender_name, m.sender_avatar.as_deref(), desk.pics);
            let face = ui.interact(rect, ui.scope_id().with("face"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            face.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &m.sender_name));
            if face.clicked() { *desk.dialog = Dialog::Person(m.sender.clone()); }
        }
    })).response;
    // The buttons of a message reach over the one before it, and stay while they are pressed or their menu is open.
    let (held, frame) = (egui::Id::unique("message-buttons"), ui.ctx().cumulative_frame_nr());
    let before = ui.data(|d| d.get_temp::<Held>(held)).filter(|h| h.frame + 1 >= frame);
    let kept = before.filter(|h| h.open || ui.rect_contains_pointer(h.bar));
    let hovered = match kept { Some(h) => h.row == response.id, None => ui.rect_contains_pointer(response.rect) && !ui.input(|i| i.pointer.any_down()) };
    let area = Rect::from_min_max(egui::pos2(response.rect.left() + if thread { 4.0 } else { 14.0 }, top), response.rect.max);
    let fill = if target { p.raised } else if m.highlighted && !bubble { p.tint } else if hovered { p.hover } else { Color32::TRANSPARENT };
    if fill != Color32::TRANSPARENT { ui.painter().set(back, egui::Shape::rect_filled(area, 8, fill)); }
    if target || m.highlighted && !bubble { ui.painter().rect_filled(Rect::from_min_size(area.min, vec2(3.0, area.height())), 2, p.accent); }
    if irc { ui.painter().text(egui::pos2(response.rect.left() + 28.0, top + 11.0), Align2::CENTER_CENTER, clock(m.time_ms), FontId::proportional(10.0), p.muted); }
    else if hovered || last || settings.view.times {
        // The face takes the place next to the name, so the time goes below it.
        let y = if follows || own { top + 11.0 } else { (top + 11.0).max(response.rect.top() + if compact { 45.0 } else { 55.0 }) };
        if follows || own || y < response.rect.bottom() + 6.0 { ui.painter().text(egui::pos2(response.rect.left() + if thread { 26.0 } else { 42.0 }, y), Align2::CENTER_CENTER, clock(m.time_ms), FontId::proportional(10.0), p.muted); }
    }
    if let Some(why) = &m.warning {
        // The name stands before the text there.
        if irc { doubt = response.rect.left() + 52.0; }
        let spot = Rect::from_center_size(egui::pos2(doubt, top + 11.0), vec2(16.0, 16.0));
        icon::paint(ui.painter(), icon::within(spot, 12.0), Icon::Alert, p.alert);
        let why = i18n::said(why);
        let hover = ui.interact(spot, ui.scope_id().with(("doubt", &m.key)), Sense::hover());
        hover.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &why));
        hover.on_hover_text(&why);
    }
    readers(ui, m, last, area, desk.pics);
    let Some(id) = m.event_id.clone() else { return response };
    // Quick actions while the pointer is over the message.
    if hovered {
        let state = desk.pics.state;
        // A menu stays below its button while it is open.
        let all = kept.filter(|h| h.open).map_or_else(|| ui.input(|i| i.modifiers.shift), |h| h.all);
        let text = if let Body::Text { plain, .. } = &m.body { plain.as_str() } else { "" };
        let gone = matches!(m.body, Body::Redacted);
        let pinned = state.rooms.iter().any(|r| r.id == state.timeline.room && r.pinned.contains(&id));
        let may_delete = !gone && (m.mine || state.members.iter().any(|x| x.user_id == state.me.user_id && x.power >= 50));
        let mut quick = vec![Quick::React, Quick::Reply];
        if !thread { quick.push(Quick::Thread); }
        if m.editable && !text.is_empty() { quick.push(Quick::Edit); }
        if matches!(m.body, Body::Media { .. }) { quick.push(Quick::Save); }
        if all {
            if !gone && m.body != Body::Undecryptable { quick.push(Quick::Forward); }
            if !text.is_empty() { quick.push(Quick::Text); }
            quick.extend([Quick::Link, Quick::Pin]);
            if may_delete { quick.push(Quick::Delete); }
        }
        quick.push(Quick::More);
        // Where there is little room, those go first that are there without Shift as well.
        while quick.len() > 4 && 34.0 * quick.len() as f32 + 20.0 > response.rect.width() { quick.remove(0); }
        let wide = 34.0 * quick.len() as f32;
        let bar = Rect::from_min_size(egui::pos2(response.rect.right() - wide - 14.0, (top - 26.0).max(ui.clip_rect().top() + 2.0)), vec2(wide, 34.0));
        ui.painter().rect(bar, 8, p.page, Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
        let mut open = false;
        ui.scope_builder(egui::UiBuilder::new().id_salt("buttons").max_rect(bar.shrink(3.0)).layout(Layout::left_to_right(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for what in quick {
                let (icon, label) = match what {
                    Quick::React => (Icon::React, t("React")), Quick::Reply => (Icon::Reply, t("Reply")), Quick::Thread => (Icon::Threads, t("Reply in thread")), Quick::Edit => (Icon::Edit, t("Edit")), Quick::Save => (Icon::Download, t("Download")),
                    Quick::Forward => (Icon::Forward, t("Forward")), Quick::Text => (Icon::Copy, t("Copy text")), Quick::Link => (Icon::Link, t("Copy link")), Quick::Pin => (Icon::Pin, if pinned { t("Unpin") } else { t("Pin") }),
                    Quick::Delete => (Icon::Trash, t("Delete at once")), Quick::More => (Icon::More, t("More")),
                };
                let (usual, touched) = if what == Quick::Delete { (p.alert, p.alert) } else { (p.muted, p.text) };
                // Named, so that others coming and going don't make it a different button.
                let button = ui.push_id(label, |ui| icon_colored(ui, icon, label, 28.0, false, usual, touched)).inner;
                let clicked = button.clicked();
                match what {
                    Quick::React => reactions(&button, &id, thread, desk),
                    Quick::More => { egui::Popup::menu(&button).show(|ui| menu(ui, m, &id, desk)); }
                    _ if !clicked => {}
                    Quick::Reply => answer(m, &id, desk),
                    Quick::Thread => desk.out.push(Command::OpenThread(id.clone())),
                    Quick::Edit => desk.composer.edit(id.clone(), text.to_owned()),
                    Quick::Save => if let Body::Media { media, .. } = &m.body { save(ui.ctx(), media); },
                    Quick::Forward => *desk.dialog = Dialog::Forward { event_id: id.clone(), search: String::new(), sent: Vec::new() },
                    Quick::Text => ui.ctx().copy_text(text.to_owned()),
                    Quick::Link => ui.ctx().copy_text(format!("https://matrix.to/#/{}/{id}", state.timeline.room)),
                    Quick::Pin => desk.out.push(Command::Pin { event_id: id.clone(), pinned: !pinned }),
                    Quick::Delete => desk.out.push(Command::Delete { event_id: id.clone(), thread }),
                }
                if matches!(what, Quick::React | Quick::More) { open |= egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&button)); }
            }
        });
        ui.data_mut(|d| d.insert_temp(held, Held { row: response.id, bar, open, all, frame }));
    }
    // Text takes right clicks for itself, so they are looked for here. Links have a menu of their own.
    let now = ui.ctx().cumulative_frame_nr();
    let asked = response.contains_pointer() && ui.input(|i| i.pointer.secondary_clicked()) && ui.data(|d| d.get_temp::<u64>(rich::own_menu())) != Some(now);
    egui::Popup::menu(&response).open_memory(asked.then_some(egui::SetOpenCommand::Bool(true))).at_pointer_fixed().show(|ui| menu(ui, m, &id, desk));
    response
}

/// The emoji to choose from, opened by this button.
fn reactions(button: &egui::Response, id: &str, thread: bool, desk: &mut Desk) {
    if button.clicked() { desk.out.push(Command::LoadStickers); }
    let state = desk.pics.state;
    egui::Popup::menu(button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| match emoji::picker(ui, &state.recent_emoji, desk.pics) {
        Some(emoji::Pick::Plain(emoji)) => { desk.out.push(Command::React { event_id: id.to_owned(), key: emoji.clone(), thread }); desk.out.push(Command::UsedEmoji(emoji)); ui.close(); }
        Some(emoji::Pick::Own(own)) => { desk.out.push(Command::React { event_id: id.to_owned(), key: own.source, thread }); ui.close(); }
        None => {}
    });
}

/// The words of a message in one line.
pub(super) fn gist(body: &Body) -> String {
    match body {
        Body::Text { plain, .. } => plain.split_whitespace().collect::<Vec<_>>().join(" "),
        Body::Media { media, caption } => caption.clone().unwrap_or_else(|| media.name.clone()),
        Body::Location { text, .. } | Body::Status(text) => text.clone(),
        Body::Poll(poll) => tf("Poll: {}", &[&poll.question]),
        Body::Redacted => t("Message deleted").into(),
        Body::Undecryptable => t("Can't decrypt this message").into(),
        Body::Call { video } => if *video { t("Video call") } else { t("Voice call") }.into(),
    }
}

/// A call in the conversation: how it went and how long it took, or a way into it while it goes on.
fn call(ui: &mut Ui, m: &Message, video: bool, gutter: f32, desk: &mut Desk) -> egui::Response {
    let p = palette(ui.ctx());
    let state = desk.pics.state;
    let known = m.event_id.as_ref().and_then(|id| state.calls.get(id));
    let video = video || known.is_some_and(|c| c.video);
    let kind = if video { t("Video call") } else { t("Voice call") };
    let (outcome, direct) = known.map_or((&Outcome::Unknown, false), |c| (&c.outcome, c.direct));
    let room = state.rooms.iter().find(|r| r.id == state.timeline.room);
    let inside = state.call.as_ref().is_some_and(|c| c.room == state.timeline.room);
    // Someone may have gone without a word, which only the room itself knows.
    let running = *outcome == Outcome::Running && if direct { inside } else { inside || room.is_some_and(|r| !r.in_call.is_empty()) };
    let title = match outcome {
        Outcome::Declined(by) if *by == state.me.user_id => t("You declined a call").to_owned(),
        Outcome::Declined(_) => t("Call declined").to_owned(),
        Outcome::Unanswered if known.is_some_and(|c| c.missed) => if video { t("Missed video call") } else { t("Missed voice call") }.to_owned(),
        Outcome::Unanswered => format!("{kind} • {}", t("No answer")),
        Outcome::Over if known.is_some_and(|c| c.length_ms > 0) => format!("{kind} • {}", lasted(known.map_or(0, |c| c.length_ms))),
        _ => kind.to_owned(),
    };
    let bad = matches!(outcome, Outcome::Declined(_)) || known.is_some_and(|c| c.missed);
    let by = tf("Started by {}", &[&m.sender_name]);
    let below = if running && !direct && let Some(room) = room && room.in_call.len() > 1 { tf("In call: {}", &[&room.in_call.len().to_string()]) } else { by.clone() };
    let tall = if running { 44.0 } else { 22.0 };
    Frame::new().inner_margin(Margin::symmetric(0, 8)).show(ui, |ui| ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 0.0; ui.add_space(gutter); Frame::new().stroke(Stroke::new(1.0, if running { p.border } else { p.line })).corner_radius(8).inner_margin(Margin::symmetric(12, if running { 12 } else { 8 })).show(ui, |ui| {
        ui.allocate_ui_with_layout(vec2((ui.available_width() - 48.0).max(60.0), tall), Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if running {
                if !inside && !direct && primary(ui, t("Join"), 0.0) { desk.out.push(Command::StartCall { room: state.timeline.room.clone(), video }); }
                let gone = now_ms().saturating_sub(known.map_or(m.time_ms, |c| c.since_ms));
                ui.label(RichText::new(lasted(gone)).size(13.0).color(p.muted));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(1_000 - gone % 1_000));
            } else { ui.label(RichText::new(clock(m.time_ms)).size(12.0).color(p.muted)).on_hover_text(day(m.time_ms)); }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let side = if running { 36.0 } else { 20.0 };
                let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
                if running { ui.painter().rect_filled(rect, 8, p.raised); }
                let missed = known.is_some_and(|c| c.missed);
                let icon = match (video, bad) { (true, true) => if missed { Icon::VideoMissed } else { Icon::VideoDeclined }, (false, true) => if missed { Icon::VoiceMissed } else { Icon::VoiceDeclined }, (true, _) => Icon::Video, _ => Icon::Voice };
                icon::paint(ui.painter(), icon::within(rect, 20.0), icon, if bad { p.alert } else if running { p.text } else { p.muted });
                if running { ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(egui::Label::new(RichText::new(title).family(theme::bold_family())).truncate());
                    ui.add(egui::Label::new(RichText::new(bidi::line(&below)).color(p.muted)).truncate());
                }); }
                else { ui.add(egui::Label::new(RichText::new(title).family(theme::bold_family())).truncate()).on_hover_text(by); }
            });
        });
    }) })).response
}

fn answer(m: &Message, id: &str, desk: &mut Desk) {
    let text = if let Body::Text { plain, .. } = &m.body { plain.clone() } else { String::new() };
    desk.composer.reply = Some((id.to_owned(), format!("{}: {text}", m.sender_name)));
    desk.composer.editing = None;
    desk.composer.focus = true;
}

fn menu(ui: &mut Ui, m: &Message, id: &str, desk: &mut Desk) {
    let p = palette(ui.ctx());
    let (thread, room) = (desk.thread, desk.pics.state.timeline.room.clone());
    let id = id.to_owned();
    let text = if let Body::Text { plain, .. } = &m.body { plain.clone() } else { String::new() };
    ui.set_min_width(220.0);
    Frame::new().inner_margin(Margin::symmetric(12, 0)).show(ui, |ui| ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 4.0; for key in ["👍", "❤️", "😂", "🎉", "👀"] {
        let (rect, one) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
        one.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, key));
        if one.hovered() || one.has_focus() { ui.painter().circle_filled(rect.center(), 18.0, p.raised); }
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, key, FontId::new(18.0, theme::face_family(key)), p.text);
        if one.clicked() { desk.out.push(Command::React { event_id: id.clone(), key: key.into(), thread }); ui.close(); }
    } }));
    separator(ui);
    if item(ui, Icon::Reply, t("Reply"), p.text).clicked() { answer(m, &id, desk); ui.close(); }
    if !thread && item(ui, Icon::Threads, t("Reply in thread"), p.text).clicked() { desk.out.push(Command::OpenThread(id.clone())); ui.close(); }
    if m.editable && !text.is_empty() && item(ui, Icon::Edit, t("Edit"), p.text).clicked() { desk.composer.edit(id.clone(), text.clone()); ui.close(); }
    if let Body::Poll(poll) = &m.body && m.mine && !poll.closed && item(ui, Icon::Poll, t("End poll"), p.text).clicked() { desk.out.push(Command::Compose { action: compose::Action::EndPoll(id.clone()), reply_to: None, thread }); ui.close(); }
    if !matches!(m.body, Body::Redacted | Body::Undecryptable) && item(ui, Icon::Forward, t("Forward"), p.text).clicked() { *desk.dialog = Dialog::Forward { event_id: id.clone(), search: String::new(), sent: Vec::new() }; ui.close(); }
    if !text.is_empty() && item(ui, Icon::Copy, t("Copy text"), p.text).clicked() { ui.ctx().copy_text(text); ui.close(); }
    if item(ui, Icon::Link, t("Copy link"), p.text).clicked() { ui.ctx().copy_text(format!("https://matrix.to/#/{room}/{id}")); ui.close(); }
    let pinned = desk.pics.state.rooms.iter().any(|r| r.id == room && r.pinned.contains(&id));
    if item(ui, Icon::Pin, if pinned { t("Unpin") } else { t("Pin") }, p.text).clicked() { desk.out.push(Command::Pin { event_id: id.clone(), pinned: !pinned }); ui.close(); }
    if desk.pics.state.settings.developer && item(ui, Icon::File, t("View source"), p.text).clicked() { desk.out.push(Command::Room { room, action: rooms::Action::Source(id.clone()) }); ui.close(); }
    if !m.mine || !matches!(m.body, Body::Redacted) { separator(ui); }
    if !m.mine && item(ui, Icon::Alert, t("Report"), p.alert).clicked() { *desk.dialog = Dialog::Report { event_id: Some(id.clone()), reason: String::new() }; ui.close(); }
    if !matches!(m.body, Body::Redacted) && item(ui, Icon::Trash, t("Delete"), p.alert).on_hover_text(t("Hold Shift to delete without being asked")).clicked() {
        if ui.input(|i| i.modifiers.shift) { desk.out.push(Command::Delete { event_id: id, thread }); } else { *desk.dialog = Dialog::Delete { event_id: id, thread }; }
        ui.close();
    }
}

fn content(ui: &mut Ui, m: &Message, desk: &mut Desk) {
    let p = palette(ui.ctx());
    match &m.body {
        Body::Text { plain, html, emote, notice } => {
            if desk.pics.state.settings.view.big_emoji && !*emote && !*notice && rich::only_emoji(plain) {
                ui.add(egui::Label::new(RichText::new(plain.trim()).size(40.0).family(egui::FontFamily::Name("faces".into()))).selectable(true).wrap());
                return;
            }
            let blocks = rich::parsed(plain, html.as_deref());
            if *emote { ui.label(RichText::new(bidi::line(&m.sender_name)).italics()); }
            if let Some(link) = rich::show(ui, &blocks, p, *notice, *emote, desk.pics) { *desk.link = Some(link); }
            if let Some(url) = &m.link { preview(ui, url, desk); }
        }
        Body::Media { media, caption } => {
            match media.kind {
                Attachment::Image => image(ui, media, desk),
                Attachment::Video => video(ui, media, desk),
                Attachment::Audio | Attachment::Voice => sound(ui, media, desk),
                Attachment::File => file(ui, media, desk.out),
            }
            if let Some(c) = caption && let Some(link) = rich::show(ui, &rich::parsed(c, None), p, false, false, desk.pics) { *desk.link = Some(link); }
        }
        Body::Location { text, geo } => {
            Frame::new().fill(p.hover).corner_radius(8).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.label(text);
                if let Some((lat, lon)) = place(geo) {
                    ui.label(RichText::new(format!("{lat:.5}, {lon:.5}")).small().color(p.muted));
                    if ui.button(t("Open map")).clicked() { *desk.link = Some(format!("https://www.openstreetmap.org/?mlat={lat}&mlon={lon}#map=16/{lat}/{lon}")); }
                }
            });
        }
        Body::Poll(poll) => {
            ui.scope(|ui| {
                ui.set_max_width(ui.available_width().min(550.0));
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    icon::paint(ui.painter(), rect, Icon::Poll, p.muted);
                    ui.add(egui::Label::new(RichText::new(&poll.question).family(theme::bold_family())).wrap());
                });
                let hidden = poll.secret && !poll.closed;
                let total: usize = poll.answers.iter().map(|a| a.votes).sum();
                for a in &poll.answers {
                    let label = if hidden { a.text.clone() } else { format!("{}  ({})", a.text, a.votes) };
                    if answer_box(ui, a, &label, !poll.closed, (!hidden && total > 0).then_some(a.votes as f32 / total as f32)) && let Some(id) = &m.event_id {
                        desk.out.push(Command::Vote { event_id: id.clone(), answers: vote(poll, &a.id), thread: desk.thread });
                    }
                }
                let note = if poll.closed { t("Poll closed") } else if hidden { t("Results are shown when the poll ends") } else { "" };
                if !note.is_empty() { ui.label(RichText::new(note).small().color(p.muted)); }
            });
        }
        Body::Redacted => { ui.label(RichText::new(t("Message deleted")).italics().color(p.muted)); }
        Body::Undecryptable => { ui.label(RichText::new(t("Can't decrypt this message yet. Its key hasn't reached this session.")).italics().color(p.muted)); }
        Body::Status(_) | Body::Call { .. } => {}
    }
}

/// One answer of a poll: a box with a dot to fill, the votes, and a bar that shows its part of them all. True once it was clicked.
fn answer_box(ui: &mut Ui, answer: &PollAnswer, label: &str, open: bool, part: Option<f32>) -> bool {
    let p = palette(ui.ctx());
    let width = ui.available_width();
    let text = ui.painter().layout(answer.text.clone(), FontId::proportional(15.0), p.text, width - 100.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, text.size().y + if part.is_some() { 38.0 } else { 24.0 }), if open { Sense::click() } else { Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, open, answer.mine, label));
    let over = open && (response.hovered() || response.has_focus());
    ui.painter().rect(rect, 8, if over { p.hover } else { p.page }, Stroke::new(1.0, if answer.mine { p.accent } else if over { p.muted } else { p.border }), egui::StrokeKind::Inside);
    let middle = rect.top() + 12.0 + text.size().y / 2.0;
    let dot = egui::pos2(rect.left() + 21.0, middle);
    ui.painter().circle_stroke(dot, 8.0, Stroke::new(1.5, if answer.mine { p.accent } else { p.border }));
    if answer.mine { ui.painter().circle_filled(dot, 4.5, p.accent); }
    ui.painter().galley(egui::pos2(rect.left() + 40.0, rect.top() + 12.0), text, p.text);
    if let Some(part) = part {
        ui.painter().text(egui::pos2(rect.right() - 14.0, middle), Align2::RIGHT_CENTER, answer.votes, FontId::proportional(13.0), p.muted);
        let bar = Rect::from_min_max(egui::pos2(rect.left() + 40.0, rect.bottom() - 16.0), egui::pos2(rect.right() - 14.0, rect.bottom() - 10.0));
        ui.painter().rect_filled(bar, 3, p.raised);
        if part > 0.0 { ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * part).max(6.0), 6.0)), 3, if answer.mine { p.accent } else { p.muted }); }
    }
    response.clicked()
}

/// Coordinates from a `geo:` address, refusing anything out of range.
pub(super) fn place(geo: &str) -> Option<(f64, f64)> {
    let mut parts = geo.strip_prefix("geo:")?.split([',', ';', '?']);
    let (lat, lon): (f64, f64) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    (lat.abs() <= 90.0 && lon.abs() <= 180.0).then_some((lat, lon))
}

fn preview(ui: &mut Ui, url: &str, desk: &mut Desk) {
    let state = desk.pics.state;
    let encrypted = state.rooms.iter().any(|r| r.id == state.timeline.room && r.encrypted);
    if !(if encrypted { state.settings.link_previews_encrypted } else { state.settings.link_previews }) { return; }
    let p = palette(ui.ctx());
    match state.links.get(url) {
        None => if !desk.pics.quiet && !desk.out.iter().any(|c| matches!(c, Command::PreviewLink(u) if u == url)) { desk.out.push(Command::PreviewLink(url.into())); },
        Some(None) => {}
        Some(Some(found)) => {
            let card = Frame::new().fill(p.hover).corner_radius(8).inner_margin(Margin::same(10)).show(ui, |ui| ui.horizontal_top(|ui| {
                ui.set_max_width(ui.available_width().min(460.0));
                if let Some(picture) = found.image.as_deref().and_then(|i| desk.pics.get(ui.ctx(), i, 200)) { ui.add(egui::Image::new(&picture).max_size(vec2(96.0, 72.0)).corner_radius(5)); }
                ui.vertical(|ui| {
                    if !found.site.is_empty() { ui.label(RichText::new(&found.site).small().color(p.muted)); }
                    ui.add(egui::Label::new(RichText::new(&found.title).family(theme::bold_family())).truncate());
                    if !found.text.is_empty() { ui.add(egui::Label::new(RichText::new(&found.text).small().color(p.muted)).wrap()); }
                });
            })).response.interact(Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(url);
            if card.clicked() { *desk.link = Some(url.into()); }
        }
    }
}

/// What to show in the conversation. The server can't make encrypted pictures smaller, but the sender may have.
fn small_source(media: &Media) -> &str { media.thumbnail.as_deref().filter(|_| !media.source.starts_with("mxc://")).unwrap_or(&media.source) }

/// Holds the place of a picture that isn't there yet, so the conversation doesn't jump.
fn hold(ui: &mut Ui, media: &Media, most: egui::Vec2) {
    let scale = (most.x / media.width as f32).min(most.y / media.height.max(1) as f32).min(1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(media.width as f32, media.height as f32) * scale, Sense::hover());
    ui.painter().rect_filled(rect, 8, palette(ui.ctx()).raised);
}

/// The room that a picture gets in the conversation.
fn most(ui: &Ui, state: &State) -> egui::Vec2 { let (x, y) = if state.settings.view.large_pictures { (800.0, 600.0) } else { (420.0, 320.0) }; vec2(ui.available_width().min(x), y) }

fn image(ui: &mut Ui, media: &Media, desk: &mut Desk) {
    let state = desk.pics.state;
    let most = most(ui, state);
    let source = small_source(media);
    if !desk.pics.state.eager() && !desk.pics.state.pictures.contains_key(source) {
        if ui.button(tf("Show picture ({})", &[&size(media.size)])).clicked() { desk.out.push(Command::LoadPicture { source: source.into(), size: 800 }); }
        return;
    }
    match desk.pics.get(ui.ctx(), source, 800) {
        Some(texture) => {
            let shown = ui.add(egui::Image::new(&texture).max_size(most).corner_radius(8).sense(Sense::click())).on_hover_text(&media.name).on_hover_cursor(egui::CursorIcon::ZoomIn);
            // Moves while the pointer is over it, or all the time.
            if media.mime == "image/gif" || media.mime == "image/apng" {
                let wanted = shown.hovered() || state.settings.view.play_gifs;
                let known = state.moving.iter().find(|m| m.0 == media.source);
                match known.and_then(|m| m.1.as_ref()).filter(|_| wanted) {
                    Some(step) => { let texture = desk.pics.step(ui.ctx(), &media.source, step); egui::Image::new(&texture).corner_radius(8).paint_at(ui, shown.rect); }
                    None => {
                        let label = Rect::from_min_size(shown.rect.left_bottom() + vec2(8.0, -28.0), vec2(34.0, 20.0));
                        ui.painter().rect_filled(label, 5, Color32::from_black_alpha(160));
                        ui.painter().text(label.center(), Align2::CENTER_CENTER, "GIF", FontId::new(11.0, theme::bold_family()), Color32::WHITE);
                        if wanted && known.is_none() && !desk.pics.quiet { desk.out.push(Command::LoadMoving(media.source.clone())); }
                    }
                }
            }
            if shown.clicked() { *desk.dialog = Dialog::Picture(media.clone()); }
        }
        None if !matches!(desk.pics.state.pictures.get(source), Some(Picture::Failed(_))) && media.width > 0 => hold(ui, media, most),
        None => file(ui, media, desk.out),
    }
}

/// A name that every system takes. The sender picks it, so only its last part is used.
pub(super) fn file_name(name: &str) -> String {
    let name: String = name.rsplit(['/', '\\']).next().unwrap_or_default().chars().map(|c| if c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') { '_' } else { c }).take(180).collect();
    let name = name.trim_matches([' ', '.']);
    if name.is_empty() { "file".into() } else { name.into() }
}

/// Asks where to put it.
pub(super) fn save(ctx: &egui::Context, media: &Media) {
    let source = media.source.clone();
    picker::ask(ctx, picker::Kind::Save(file_name(&media.name)), move |mut paths| Some(picker::Choice::Do(Command::Save { source, path: paths.pop()? })));
}

fn file(ui: &mut Ui, media: &Media, out: &mut Vec<Command>) {
    let p = palette(ui.ctx());
    Frame::new().fill(p.hover).corner_radius(8).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| ui.horizontal(|ui| {
        ui.set_max_width(ui.available_width().min(380.0));
        let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 16.0, p.page);
        icon::paint(ui.painter(), icon::within(rect, 18.0), if media.kind == Attachment::File { Icon::File } else { Icon::Attach }, p.muted);
        let kind = match media.kind { Attachment::Image => t("Image"), Attachment::Video => t("Video"), Attachment::Audio => t("Audio"), Attachment::Voice => t("Voice message"), Attachment::File => t("File") };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, Icon::Download, t("Save"), 32.0).clicked() { save(ui.ctx(), media); }
            if media.mime == "application/pdf" && media.size < 100 << 20 && ui.button(t("Read")).clicked() { out.push(Command::Read { media: media.clone(), page: 0 }); }
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.add(egui::Label::new(&media.name).truncate());
                ui.label(RichText::new(format!("{kind}, {}", size(media.size))).small().color(p.muted));
            });
        });
    }));
}

fn length(ms: u64) -> String { format!("{}:{:02}", ms / 60_000, ms / 1000 % 60) }

/// Starts this, or pauses and continues it if it is the one being played.
fn play_button(ui: &mut Ui, media: &Media, now: Option<&Playback>, out: &mut Vec<Command>) {
    let playing = now.is_some_and(|n| !n.paused);
    let p = palette(ui.ctx());
    let (rect, button) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if playing { t("Pause") } else { t("Play") }));
    ui.painter().circle_filled(rect.center(), 16.0, if button.hovered() || button.has_focus() { p.line } else { p.page });
    icon::paint(ui.painter(), icon::within(rect, 18.0), if playing { Icon::Pause } else { Icon::Play }, p.text);
    if button.clicked() { out.push(match now { Some(n) => Command::Playing(Order::Pause(!n.paused)), None => Command::Play(media.clone()) }); }
}

fn sound(ui: &mut Ui, media: &Media, desk: &mut Desk) {
    let p = palette(ui.ctx());
    let now = desk.pics.state.playback.as_ref().filter(|n| n.source == media.source);
    Frame::new().fill(p.hover).corner_radius(8).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        if media.kind == Attachment::Audio { ui.label(&media.name); }
        ui.horizontal(|ui| {
            play_button(ui, media, now, desk.out);
            let total = now.map_or(media.duration_ms, |n| n.length_ms).max(1);
            let at = now.map_or(0, |n| n.at_ms).min(total);
            let (rect, response) = ui.allocate_exact_size(vec2(220.0, 30.0), Sense::click());
            let levels: &[f32] = if media.waveform.is_empty() { &[0.12; 44] } else { &media.waveform };
            let bars = 44;
            for i in 0..bars {
                let level = levels[i * levels.len() / bars].clamp(0.08, 1.0);
                let x = rect.left() + (i as f32 + 0.5) * rect.width() / bars as f32;
                let color = if i as u64 * total < at * bars as u64 { p.accent } else { p.muted.gamma_multiply(0.6) };
                ui.painter().rect_filled(Rect::from_center_size(egui::pos2(x, rect.center().y), vec2(3.0, rect.height() * level)), 1, color);
            }
            if let (Some(_), Some(at)) = (now, response.interact_pointer_pos().filter(|_| response.clicked())) {
                desk.out.push(Command::Playing(Order::Seek((f64::from((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0) * total as f64) as u64)));
            }
            ui.label(RichText::new(if now.is_some() { format!("{} / {}", length(at), length(total)) } else { length(media.duration_ms) }).small().color(p.muted));
            if let Some(n) = now {
                let next = if n.speed < 1.25 { 1.5 } else if n.speed < 1.75 { 2.0 } else { 1.0 };
                if ui.small_button(format!("{}×", n.speed)).on_hover_text(t("Speed")).clicked() { desk.out.push(Command::Playing(Order::Speed(next))); }
            }
            if icon_button(ui, Icon::Download, t("Save"), 28.0).clicked() { save(ui.ctx(), media); }
        });
    });
}

fn video(ui: &mut Ui, media: &Media, desk: &mut Desk) {
    let p = palette(ui.ctx());
    let Some(now) = desk.pics.state.playback.as_ref().filter(|n| n.source == media.source) else {
        // Each one starts by itself once, without sound, and never over something else.
        let begun = egui::Id::unique(("begun", &media.source));
        if desk.pics.state.settings.view.play_videos && desk.pics.state.playback.is_none() && desk.pics.state.eager() && !desk.pics.quiet && media.size < 50_000_000 && ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, vec2(100.0, 60.0))) && !ui.data(|d| d.get_temp::<bool>(begun).unwrap_or(false)) {
            ui.data_mut(|d| d.insert_temp(begun, true));
            desk.out.push(Command::PlaySilently(media.clone()));
        }
        Frame::new().fill(p.hover).corner_radius(8).inner_margin(Margin::same(10)).show(ui, |ui| {
            if let Some(poster) = media.thumbnail.as_deref().filter(|_| media.width > 0 && desk.pics.state.eager()) {
                let most = most(ui, desk.pics.state);
                match desk.pics.get(ui.ctx(), poster, 800) { Some(texture) => { ui.add(egui::Image::new(&texture).max_size(most).corner_radius(8)); } None => hold(ui, media, most) }
            }
            ui.label(&media.name);
            ui.horizontal(|ui| {
                play_button(ui, media, None, desk.out);
                ui.label(RichText::new(format!("{}, {}", length(media.duration_ms), size(media.size))).small().color(p.muted));
                if icon_button(ui, Icon::Download, t("Save"), 28.0).clicked() { save(ui.ctx(), media); }
            });
        });
        return;
    };
    let most = vec2(ui.available_width().min(640.0), 400.0);
    match &now.frame {
        Some(frame) => {
            let texture = desk.pics.upload(ui.ctx(), "call:video", frame);
            ui.add(egui::Image::new(&texture).max_size(most).corner_radius(8));
        }
        None => { spinner(ui); }
    }
    ui.horizontal(|ui| {
        play_button(ui, media, Some(now), desk.out);
        let mut at = now.at_ms as f64;
        ui.spacing_mut().slider_width = 240.0;
        let slider = ui.add(egui::Slider::new(&mut at, 0.0..=now.length_ms.max(1) as f64).show_value(false));
        if slider.drag_stopped() || (slider.changed() && !slider.dragged()) { desk.out.push(Command::Playing(Order::Seek(at as u64))); }
        ui.label(RichText::new(format!("{} / {}", length(now.at_ms), length(now.length_ms))).small().color(p.muted));
        if ui.small_button(t("Stop")).clicked() { desk.out.push(Command::Playing(Order::Stop)); }
    });
}

/// The full set of answers to submit after clicking one of them.
pub(super) fn vote(poll: &Poll, clicked: &str) -> Vec<String> {
    let mut mine: Vec<String> = poll.answers.iter().filter(|a| a.mine).map(|a| a.id.clone()).collect();
    if let Some(i) = mine.iter().position(|a| a == clicked) { mine.remove(i); }
    else if poll.max <= 1 { mine = vec![clicked.into()]; }
    else if mine.len() < poll.max { mine.push(clicked.into()); }
    mine
}
