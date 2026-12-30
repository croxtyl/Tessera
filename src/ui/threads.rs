//! Threads with something new, from all rooms, as in Element's "Threads activity".
use super::*;

const WIDTH: f32 = 444.0;
const HEIGHT: f32 = 432.0;

/// How much a thread asks for attention. More is greater.
fn level(thread: &FreshThread) -> u8 { if thread.mentions > 0 { 2 } else { u8::from(thread.count > 0) } }

/// The threads the user has to do with, or all others, each with its room. What others write in muted rooms isn't listed.
fn listed(state: &State, mine: bool) -> Vec<(&FreshThread, &RoomRow)> {
    let mut found: Vec<_> = state.fresh_threads.iter().filter(|t| t.mine == mine)
        .filter_map(|t| Some((t, state.rooms.iter().find(|r| r.id == t.room && r.membership == Membership::Joined)?)))
        .filter(|(t, room)| t.mine || !room.muted).collect();
    found.sort_by_key(|(t, _)| std::cmp::Reverse((level(t), t.time_ms)));
    found
}

fn text(room: &RoomRow, thread: &FreshThread) -> String { format!("{}, {}: {}", room.name, thread.sender, thread.text) }

impl Interface {
    pub(super) fn threads_button(&mut self, ui: &mut Ui, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let most = if state.fresh_threads.is_empty() { None } else { [true, false].iter().flat_map(|mine| listed(state, *mine)).map(|(t, _)| level(t)).max() };
        let (button, _) = rooms::place(ui, t("Threads"), state.settings.wide_rail, false, 0.0, (0, false), None, |ui, rect| {
            let icon = icon::within(rect, 24.0);
            icon::paint(ui.painter(), icon, Icon::ThreadsSolid, p.muted);
            if let Some(most) = most {
                let at = icon.right_top() + vec2(-2.0, 2.0);
                ui.painter().circle_filled(at, 6.0, p.rail);
                ui.painter().circle_filled(at, 4.0, match most { 2 => p.alert, 1 => p.accent, _ => p.text });
            }
        });
        egui::Popup::menu(&button).align(egui::RectAlign::TOP_START).gap(8.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            let screen = ui.ctx().content_rect().size();
            ui.set_width(WIDTH.min(screen.x - 40.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.spacing_mut().item_spacing.x = 16.0;
                for (others, label) in [(false, t("My threads")), (true, t("Other threads"))] { if heading(ui, label, self.others == others) { self.others = others; } }
            });
            ui.painter().hline(ui.min_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, p.line));
            let found = listed(state, !self.others);
            ScrollArea::vertical().id_salt(("fresh", self.others)).max_height(HEIGHT.min(screen.y - 200.0)).min_scrolled_height(HEIGHT.min(screen.y - 200.0)).auto_shrink(false).show(ui, |ui| {
                if found.is_empty() {
                    let none = if self.others { t("No unread threads from other people.") } else { t("You don't have unread threads you've participated in.") };
                    Frame::new().inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| ui.add(egui::Label::new(RichText::new(none).size(14.0).color(p.muted)).wrap()));
                }
                for (thread, room) in found {
                    if !entry(ui, thread, room, state, pics) { continue; }
                    // The list of the room's threads is behind the thread, for going back to it.
                    if state.timeline.room != room.id { self.open(room.id.clone(), out); }
                    self.side = Side::Threads;
                    out.push(Command::Room { room: room.id.clone(), action: crate::backend::rooms::Action::Threads });
                    out.push(Command::OpenThread(thread.root.clone()));
                    ui.close();
                }
            });
        });
    }
}

/// A tab with a line below the one that is open.
fn heading(ui: &mut Ui, label: &str, open: bool) -> bool {
    let p = palette(ui.ctx());
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::new(15.0, theme::medium_family()), Color32::PLACEHOLDER);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 8.0, 44.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, open, label));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, if open || response.hovered() || response.has_focus() { p.text } else { p.muted });
    if open { ui.painter().rect_filled(Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 3.0), rect.right_bottom()), CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, p.text); }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// One thread: its room, how it began, and what is new. Returns whether it should be opened.
fn entry(ui: &mut Ui, thread: &FreshThread, room: &RoomRow, state: &State, pics: &mut Pictures) -> bool {
    let p = palette(ui.ctx());
    let width = ui.available_width();
    let mut end = 16.0 + if thread.count.max(thread.mentions) > 0 { 28.0 } else { 12.0 };
    if thread.mentions > 0 { end += 24.0; }
    let mut job = egui::text::LayoutJob::default();
    let format = |family, color| egui::TextFormat { font_id: FontId::new(14.0, family), color, ..Default::default() };
    if !thread.sender.is_empty() { job.append(&format!("{}: ", bidi::line(&thread.sender)), 0.0, format(theme::medium_family(), p.text)); }
    job.append(&bidi::line(&thread.text.split_whitespace().take(60).collect::<Vec<_>>().join(" ")), 0.0, format(egui::FontFamily::Proportional, p.muted));
    job.wrap = egui::text::TextWrapping { max_width: width - 68.0 - end - 12.0, max_rows: 2, ..Default::default() };
    let galley = (!job.text.is_empty()).then(|| ui.painter().layout_job(job));
    let high = galley.as_ref().map_or(0.0, |g| g.size().y + 2.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, (22.0 + high + 24.0).max(64.0)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text(room, thread)));
    if !ui.is_rect_visible(rect) { return response.clicked(); }
    if response.hovered() || response.has_focus() { ui.painter().rect_filled(rect, 0, p.hover); }
    paint_avatar(ui, Rect::from_center_size(egui::pos2(rect.left() + 36.0, rect.center().y), vec2(40.0, 40.0)), &room.id, &room.name, state.face(room), pics);
    let top = rect.center().y - (22.0 + high) / 2.0;
    line(ui, egui::pos2(rect.left() + 68.0, top + 11.0), width - 68.0 - end - 12.0, &bidi::line(&room.name), FontId::new(16.0, theme::bold_family()), p.text);
    if let Some(galley) = galley { ui.painter().galley(egui::pos2(rect.left() + 68.0, top + 24.0), galley, p.text); }
    let mut right = egui::pos2(rect.right() - 16.0, rect.center().y);
    if room.muted { icon::paint(ui.painter(), Rect::from_center_size(right - vec2(10.0, 0.0), vec2(20.0, 20.0)), Icon::BellOffSolid, p.faint); }
    else if level(thread) == 0 { ui.painter().circle_filled(right - vec2(6.0, 0.0), 4.0, p.text); }
    else {
        right.x -= rooms::counter(ui, right, thread.count.max(thread.mentions), Color32::TRANSPARENT, p.accent) + 4.0;
        if thread.mentions > 0 { icon::paint(ui.painter(), Rect::from_center_size(right - vec2(10.0, 0.0), vec2(20.0, 20.0)), Icon::Mention, p.accent); }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_come_first_and_muted_rooms_are_quiet() {
        let room = |id: &str, muted| RoomRow { id: id.into(), muted, ..RoomRow::default() };
        let thread = |room: &str, root: &str, count, mentions, time_ms, mine| FreshThread { room: room.into(), root: root.into(), count, mentions, time_ms, mine, ..FreshThread::default() };
        let state = State {
            rooms: vec![room("!a", false), room("!quiet", true)],
            fresh_threads: vec![thread("!a", "dot", 0, 0, 9, true), thread("!a", "old", 1, 0, 1, true), thread("!a", "new", 1, 0, 5, true), thread("!quiet", "mention", 1, 1, 0, true),
                thread("!quiet", "unheard", 3, 0, 9, false), thread("!a", "other", 0, 0, 2, false), thread("!gone", "gone", 1, 1, 9, true)],
            ..State::default()
        };
        let roots = |mine| listed(&state, mine).into_iter().map(|(t, _)| t.root.as_str()).collect::<Vec<_>>();
        assert_eq!((roots(true), roots(false)), (vec!["mention", "new", "old", "dot"], vec!["other"]));
    }
}
