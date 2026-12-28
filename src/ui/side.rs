//! The panel beside the conversation: people, search, pinned messages, threads.
use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Side { #[default] None, Info, Members, Pinned, Threads, Polls, Search }

#[derive(Default)]
pub(super) struct Looking { pub text: String, pub everywhere: bool, pub focus: bool, pub people: String }

impl Interface {
    pub(super) fn side(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, pics: &mut Pictures, link: &mut Option<String>, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let closed = Panel::top("side-title").exact_size(64.0).frame(Frame::new().inner_margin(Margin { left: 16, right: 12, top: 0, bottom: 0 })).show(ui, |ui| title(ui, match self.side { Side::Info => t("Room info"), Side::Members => t("People"), Side::Pinned => t("Pinned messages"), Side::Threads => t("Threads"), Side::Polls => t("Polls"), Side::Search => t("Search"), Side::None => "" })).inner;
        if closed { self.side = Side::None; return; }
        let empty = |ui: &mut Ui, text: &str| { ui.label(RichText::new(text).color(p.muted)); };
        Frame::new().inner_margin(Margin::symmetric(12, 12)).show(ui, |ui| match self.side {
            Side::None => {}
            Side::Info => self.about(ui, room, state, pics, out),
            Side::Members => self.members(ui, state, pics, out),
            Side::Pinned => {
                if room.pinned.is_empty() { empty(ui, t("Nothing is pinned. Pin a message from its menu to keep it here.")); }
                let mut desk = Desk { pics, out, composer: &mut self.main, dialog: &mut self.dialog, link, thread: true };
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for row in state.pinned.iter().rev() { if let Row::Message(m) = row {
                    ui.push_id(("pinned", &m.key), |ui| message(ui, m, false, true, &mut desk));
                    if let Some(id) = &m.event_id && ui.small_button(t("Show in conversation")).clicked() { desk.out.push(Command::OpenAt { room: room.id.clone(), event_id: id.clone() }); }
                    ui.separator();
                } });
            }
            Side::Threads => {
                if state.threads.is_empty() { empty(ui, t("No threads yet. Start one from a message's menu.")); }
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for thread in &state.threads {
                    let detail = format!("{}  {}  {}", named(state, &thread.sender), when(thread.time_ms), if thread.replies == 1 { t("1 reply").into() } else { tf("{} replies", &[&thread.replies.to_string()]) });
                    if row(ui, &thread.text, &detail) { out.push(Command::OpenThread(thread.root.clone())); }
                });
            }
            Side::Polls => {
                let Some((_, polls, going)) = state.polls.as_ref().filter(|p| p.0 == room.id) else { spinner(ui); return };
                if *going { ui.horizontal(|ui| { spinner(ui); ui.label(t("Searching…")); }); }
                else if polls.is_empty() { empty(ui, t("There are no polls in this room.")); }
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for poll in polls {
                    let clicked = ui.push_id(&poll.event_id, |ui| row(ui, &poll.question, &format!("{}  {}  {}", poll.sender, when(poll.time_ms), if poll.closed { t("Ended") } else { t("Running") }))).inner;
                    if clicked { out.push(Command::OpenAt { room: room.id.clone(), event_id: poll.event_id.clone() }); }
                });
            }
            Side::Search => {
                let field = search_field(ui, &mut self.looking.text, t("Search messages"), None);
                if std::mem::take(&mut self.looking.focus) { field.request_focus(); }
                let changed = ui.checkbox(&mut self.looking.everywhere, t("In all conversations")).changed();
                let mut settings = None;
                if self.looking.text.trim().is_empty() && !state.settings.searches.is_empty() {
                    ui.horizontal(|ui| { ui.label(RichText::new(t("Recent searches")).small().color(p.muted)); if ui.small_button(t("Clear")).clicked() { let mut changed = state.settings.clone(); changed.searches.clear(); settings = Some(changed); } });
                    for old in &state.settings.searches { if ui.button(old).clicked() {
                        self.looking.text = old.clone();
                        out.push(Command::Search { query: old.clone(), room: (!self.looking.everywhere).then(|| room.id.clone()) });
                    } }
                }
                let go = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let query = self.looking.text.trim().to_owned();
                if (go || changed) && !query.is_empty() {
                    let mut changed = state.settings.clone();
                    changed.searches.retain(|s| *s != query);
                    changed.searches.insert(0, query.clone());
                    changed.searches.truncate(8);
                    if changed.searches != state.settings.searches { settings = Some(changed); }
                    out.push(Command::Search { query, room: (!self.looking.everywhere).then(|| room.id.clone()) });
                }
                if let Some(settings) = settings { out.push(Command::Configure(settings)); }
                if state.search.running { ui.horizontal(|ui| { spinner(ui); ui.label(t("Searching…")); }); }
                else if !state.search.query.is_empty() && state.search.results.is_empty() { empty(ui, &tf("Nothing found for “{}”.", &[&state.search.query])); }
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for (i, found) in state.search.results.iter().enumerate() {
                    let place = state.rooms.iter().find(|r| r.id == found.room).filter(|_| self.looking.everywhere).map(|r| format!("  {}", r.name)).unwrap_or_default();
                    let clicked = ui.push_id(i, |ui| row(ui, &found.text, &format!("{}  {}{place}", named(state, &found.sender), when(found.time_ms)))).inner;
                    if clicked { out.push(Command::OpenAt { room: found.room.clone(), event_id: found.event_id.clone() }); }
                });
            }
        });
    }

    /// What the room is about, and the way to everything else in it.
    fn about(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                avatar(ui, &room.id, &room.name, state.face(room), 80.0, pics);
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(bidi::line(&room.name)).size(20.0).family(theme::bold_family())).wrap());
                let (icon, text, color) = if room.encrypted { (Icon::Lock, t("End-to-end encrypted"), p.accent) } else { (Icon::LockOff, t("Not encrypted"), p.muted) };
                let text = ui.painter().layout_no_wrap(text.to_owned(), FontId::new(12.5, theme::bold_family()), color);
                let (badge, response) = ui.allocate_exact_size(text.size() + vec2(38.0, 8.0), Sense::hover());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text.text()));
                ui.painter().rect_filled(badge, badge.height() / 2.0, if room.encrypted { p.tint } else { p.raised });
                icon::paint(ui.painter(), Rect::from_center_size(badge.left_center() + vec2(17.0, 0.0), vec2(14.0, 14.0)), icon, color);
                ui.painter().galley(badge.min + vec2(28.0, 4.0), text.clone(), color);
                if !room.topic.is_empty() { ui.add_space(4.0); ui.add(egui::Label::new(RichText::new(bidi::line(&room.topic)).color(p.muted)).wrap()); }
            });
            ui.add_space(8.0);
            ui.separator();
            ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let number = |ui: &Ui, row: &egui::Response, count: usize| if count > 0 { ui.painter().text(row.rect.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, count, FontId::proportional(14.0), p.muted); };
                if item(ui, Icon::Search, t("Search"), p.text).clicked() { self.beside(Side::Search, room, state, out); }
                let people = item(ui, Icon::People, t("People"), p.text);
                people.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} {}", t("People"), room.members)));
                number(ui, &people, room.members as usize);
                if people.clicked() { self.beside(Side::Members, room, state, out); }
                if item(ui, Icon::Threads, t("Threads"), p.text).clicked() { self.beside(Side::Threads, room, state, out); }
                if item(ui, Icon::Poll, t("Polls"), p.text).clicked() { self.beside(Side::Polls, room, state, out); }
                let pinned = item(ui, Icon::Pin, t("Pinned messages"), p.text);
                number(ui, &pinned, room.pinned.len());
                if pinned.clicked() { self.beside(Side::Pinned, room, state, out); }
                ui.separator();
                if item(ui, Icon::Star, if room.favourite { t("Remove from favourites") } else { t("Add to favourites") }, p.text).clicked() { out.push(Command::Favourite { room: room.id.clone(), on: !room.favourite }); }
                if item(ui, Icon::Person, t("Invite"), p.text).clicked() { self.dialog = Dialog::Invite { room: room.id.clone(), who: String::new() }; }
                if item(ui, Icon::Link, t("Copy link"), p.text).clicked() { out.push(Command::Room { room: room.id.clone(), action: crate::backend::rooms::Action::CopyLink }); }
                if item(ui, Icon::Right, t("Go to a date"), p.text).clicked() { self.dialog = Dialog::Date(String::new()); }
                if item(ui, Icon::Export, t("Export conversation"), p.text).clicked() { self.dialog = Dialog::Export { format: Default::default(), media: false }; }
                if item(ui, Icon::Settings, t("Room settings"), p.text).clicked() { self.room_settings(room, state, room::Tab::General, out); }
                if state.settings.developer && item(ui, Icon::Widget, t("Developer tools"), p.text).clicked() { self.dialog = Dialog::tools(); }
                ui.separator();
                if item(ui, Icon::Flag, t("Report this room"), p.alert).clicked() { self.dialog = Dialog::Report { event_id: None, reason: String::new() }; }
                if item(ui, Icon::Leave, t("Leave room"), p.alert).clicked() { self.dialog = Dialog::Leave(room.id.clone()); }
            });
        });
    }

    fn members(&mut self, ui: &mut Ui, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let room = &state.timeline.room;
        search_field(ui, &mut self.looking.people, t("Find someone"), None);
        ui.add_space(4.0);
        if primary(ui, t("Invite"), ui.available_width()) { self.dialog = Dialog::Invite { room: room.clone(), who: String::new() }; }
        ui.add_space(4.0);
        let wanted = self.looking.people.trim().to_lowercase();
        let shown: Vec<_> = state.members.iter().filter(|m| wanted.is_empty() || m.name.to_lowercase().contains(&wanted) || m.user_id.to_lowercase().contains(&wanted)).collect();
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, 48.0, shown.len(), |ui, range| for m in &shown[range] {
            let back = ui.painter().add(egui::Shape::Noop);
            let row = ui.horizontal(|ui| {
                ui.set_min_height(48.0);
                ui.set_width(ui.available_width());
                ui.add_space(4.0);
                let face = avatar(ui, &m.user_id, &m.name, m.avatar.as_deref(), 32.0, pics);
                if let Some(presence) = state.presence.get(&m.user_id) { dot(ui, face.rect, presence, p.side); }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(6.0);
                    let role = if m.invited { t("Invited") } else { role(m.power) };
                    if !role.is_empty() { ui.label(RichText::new(role).small().color(p.muted)); }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let good = state.trusted.contains(&m.user_id);
                        ui.scope(|ui| { ui.set_max_width((ui.available_width() - if good { 22.0 } else { 0.0 }).max(10.0)); ui.add(egui::Label::new(bidi::line(&m.name)).truncate()); });
                        if good { trusted(ui, 16.0); }
                    });
                });
            }).response.interact(Sense::click()).on_hover_text(state.presence.get(&m.user_id).map_or_else(|| m.user_id.clone(), |p| format!("{}\n{} {}", m.user_id, around(p), p.said)));
            if ui.rect_contains_pointer(row.rect) { ui.painter().set(back, egui::Shape::rect_filled(row.rect, 8, p.hover)); }
            if row.clicked() { self.dialog = Dialog::Person(m.user_id.clone()); }
            row.context_menu(|ui| self.person_actions(ui, m, state, out));
        });
    }

    /// What can be done about someone in the open room.
    pub(super) fn person_actions(&mut self, ui: &mut Ui, m: &MemberRow, state: &State, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let user = &m.user_id;
        let me = *user == state.me.user_id;
        let mine = state.members.iter().find(|m| m.user_id == state.me.user_id).map_or(0, |m| m.power);
        if !me {
            if ui.button(t("Mention")).clicked() { self.main.mention(&m.name, user); self.dialog = Dialog::None; ui.close(); }
            let ignored = state.account.ignored.contains(user);
            if ui.button(if ignored { t("Stop ignoring") } else { t("Ignore") }).clicked() { out.push(Command::Account(crate::backend::account::Action::Ignore { user: user.clone(), on: !ignored })); ui.close(); }
            if ui.button(t("Verify")).clicked() { out.push(Command::Verify(Some(user.clone()))); self.dialog = Dialog::None; ui.close(); }
            if ui.button(t("Message")).clicked() { out.push(Command::StartDirect(user.clone())); self.dialog = Dialog::None; ui.close(); }
        }
        if mine >= 50 && (me || mine > m.power) {
            ui.menu_button(t("Role"), |ui| for (value, name) in [(100, t("Admin")), (50, t("Moderator")), (0, t("Member"))] {
                if value <= mine && ui.radio(m.power == value, name).clicked() { self.dialog = Dialog::Role { user: user.clone(), value, own: me }; ui.close(); }
            });
            if !me {
                if ui.button(RichText::new(t("Remove from room")).color(p.alert)).clicked() { self.dialog = Dialog::Kick { user: user.clone(), reason: String::new(), ban: false }; ui.close(); }
                if ui.button(RichText::new(t("Ban from room")).color(p.alert)).clicked() { self.dialog = Dialog::Kick { user: user.clone(), reason: String::new(), ban: true }; ui.close(); }
                if ui.button(RichText::new(t("Delete their recent messages")).color(p.alert)).clicked() { self.dialog = Dialog::Sweep(user.clone()); ui.close(); }
            }
        }
    }
}

pub(super) fn role(power: i64) -> &'static str { if power >= 100 { t("Admin") } else if power >= 50 { t("Moderator") } else { "" } }

/// The name of a panel and the button that closes it. True once that was pressed.
pub(super) fn title(ui: &mut Ui, text: &str) -> bool {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let closed = icon_button(ui, Icon::Close, t("Close"), 32.0).clicked();
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(text).size(16.0).family(theme::bold_family())).truncate()));
        closed
    }).inner
}

/// Two lines of text that can be clicked.
fn row(ui: &mut Ui, title: &str, detail: &str) -> bool {
    let p = palette(ui.ctx());
    let back = ui.painter().add(egui::Shape::Noop);
    let response = Frame::new().inner_margin(Margin::symmetric(8, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(detail).small().color(p.muted)).truncate());
        ui.add(egui::Label::new(title.lines().next().unwrap_or_default()).truncate());
    }).response.interact(Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    if response.hovered() { ui.painter().set(back, egui::Shape::rect_filled(response.rect, 8, p.hover)); }
    response.clicked()
}
