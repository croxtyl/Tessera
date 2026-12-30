//! The panel beside the conversation: what the room is about, its people, threads, files and more.
use super::*;
use crate::backend::rooms::Action;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Side { #[default] None, Info, Members, Person, Pinned, Threads, Polls, Files, Extensions, /** The conversation, next to its call. */ Chat }

#[derive(Default)]
pub(super) struct Looking { pub text: String, pub everywhere: bool, pub focus: bool, pub people: String, /** Results stand where the conversation was. */ pub open: bool, /** Whose card is open. */ pub person: String, /** All of a long topic is shown. */ topic: bool }

impl Interface {
    pub(super) fn side(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, pics: &mut Pictures, link: &mut Option<String>, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let mut turn = None;
        Panel::top("side-title").exact_size(64.0).frame(Frame::new().inner_margin(Margin::symmetric(16, 0))).show(ui, |ui| {
            if self.side == Side::Info {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if shut(ui, Icon::Close, t("Close")) { turn = Some(Side::None); }
                    self.search_box(ui, room, state, out);
                });
                return;
            }
            let (name, back) = match self.side { Side::Members => (t("People"), Side::Info), Side::Person => (t("Profile"), Side::Members), Side::Pinned => (t("Pinned messages"), Side::Info), Side::Threads => (t("Threads"), Side::Info), Side::Polls => (t("Polls"), Side::Info), Side::Files => (t("Files"), Side::Info), Side::Extensions => (t("Extensions"), Side::Info), Side::Chat => (t("Chat"), Side::None), _ => ("", Side::None) };
            let (closed, went) = title(ui, name, back != Side::None);
            if closed { turn = Some(Side::None); } else if went { turn = Some(back); }
        });
        if let Some(side) = turn { self.side = side; return; }
        let empty = |ui: &mut Ui, icon: Icon, title: &str, more: &str| { ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.18);
            let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            ui.painter().rect_filled(rect, 8, p.hover);
            icon::paint(ui.painter(), icon::within(rect, 32.0), icon, p.muted);
            ui.add_space(12.0);
            ui.add(egui::Label::new(RichText::new(title).size(17.0).family(theme::bold_family())).wrap());
            if !more.is_empty() { ui.add(egui::Label::new(RichText::new(more).color(p.muted)).wrap()); }
        }); };
        let inset = Frame::new().inner_margin(Margin::symmetric(16, 12));
        match self.side {
            Side::None => {}
            Side::Info => self.about(ui, room, state, pics, out),
            Side::Members => self.members(ui, room, state, pics, out),
            Side::Person => { let id = self.looking.person.clone(); ScrollArea::vertical().auto_shrink(false).show(ui, |ui| { if self.person(ui, &id, state, pics, out) { self.side = Side::None; } }); }
            Side::Chat => {
                self.composer(ui, false, if room.encrypted { t("Send a message…") } else { t("Send an unencrypted message…") }, state, pics, out);
                let seen = timeline(ui, &state.timeline, &mut Desk { pics, out, composer: &mut self.main, dialog: &mut self.dialog, link, thread: false });
                self.mark_read(state, &state.timeline, false, seen, out);
            }
            Side::Pinned => {
                if room.pinned.is_empty() { inset.show(ui, |ui| empty(ui, Icon::Pin, t("Pin important messages so that they can be easily discovered"), t("Choose “Pin” in the menu of a message to keep it here."))); return; }
                let mut desk = Desk { pics, out, composer: &mut self.main, dialog: &mut self.dialog, link, thread: true };
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for row in state.pinned.iter().rev() { if let Row::Message(m) = row {
                    ui.push_id(("pinned", &m.key), |ui| message(ui, m, false, true, &mut desk));
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        if let Some(id) = &m.event_id && text_link(ui, t("View in timeline"), 13.0).clicked() { desk.out.push(Command::OpenAt { room: room.id.clone(), event_id: id.clone() }); }
                    });
                    separator(ui);
                } });
            }
            Side::Threads => {
                if state.threads.is_empty() { inset.show(ui, |ui| empty(ui, Icon::Threads, t("Threads help keep your conversations on-topic and easy to track."), t("Use “Reply in thread” when hovering over a message."))); return; }
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for thread in &state.threads { if self.thread_row(ui, thread, state, pics) { out.push(Command::OpenThread(thread.root.clone())); } });
            }
            Side::Polls => {
                let Some((_, polls, going)) = state.polls.as_ref().filter(|p| p.0 == room.id) else { ui.vertical_centered(spinner); return };
                if *going { inset.show(ui, |ui| ui.horizontal(|ui| { spinner(ui); ui.label(t("Searching…")); })); }
                else if polls.is_empty() { inset.show(ui, |ui| empty(ui, Icon::Poll, t("There are no polls in this room."), "")); }
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for poll in polls {
                    let detail = format!("{}  {}  {}", poll.sender, when(poll.time_ms), if poll.closed { t("Ended") } else { t("Running") });
                    if ui.push_id(&poll.event_id, |ui| row(ui, if poll.closed { Icon::PollEnd } else { Icon::Poll }, &poll.question, &detail)).inner { out.push(Command::OpenAt { room: room.id.clone(), event_id: poll.event_id.clone() }); }
                });
            }
            Side::Files => {
                let files: Vec<&Message> = state.timeline.rows.iter().rev().filter_map(|r| match r { Row::Message(m) if matches!(m.body, Body::Media { .. }) => Some(&**m), _ => None }).collect();
                if files.is_empty() && state.timeline.at_start { inset.show(ui, |ui| empty(ui, Icon::File, t("No files visible in this room"), t("Attach files from chat or just drag and drop them anywhere in a room."))); return; }
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    for m in files { let Body::Media { media, .. } = &m.body else { continue };
                        let icon = match media.kind { Attachment::Image => Icon::Image, Attachment::Video => Icon::VideoOutline, Attachment::Audio | Attachment::Voice => Icon::VolumeOn, Attachment::File => Icon::File };
                        if ui.push_id(&m.key, |ui| row(ui, icon, &media.name, &format!("{}  {}  {}", m.sender_name, when(m.time_ms), size(media.size)))).inner && let Some(id) = &m.event_id { out.push(Command::OpenAt { room: room.id.clone(), event_id: id.clone() }); }
                    }
                    if !state.timeline.at_start { ui.vertical_centered(|ui| { ui.add_space(8.0); if state.timeline.loading { spinner(ui); } else if text_button(ui, t("Look further back")) { out.push(Command::LoadOlder { thread: false }); } }); }
                });
            }
            Side::Extensions => {
                let widgets = if state.details.room == room.id { &state.details.widgets[..] } else { &[] };
                if widgets.is_empty() { inset.show(ui, |ui| empty(ui, Icon::Extensions, t("Boost productivity with more tools, widgets and bots"), t("Extensions that were added to this room are shown here."))); }
                for widget in widgets { if row(ui, Icon::Extensions, &widget.name, &widget.url) { out.push(Command::OpenWidget { room: room.id.clone(), widget: widget.clone() }); } }
                inset.show(ui, |ui| { let wide = ui.available_width(); if labelled(ui, Icon::Plus, t("Add extensions"), wide, false) { self.room_settings(room, state, room::Tab::Widgets, out); } });
            }
        }
    }

    /// The field that looks for messages. What it finds stands where the conversation was.
    fn search_box(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, out: &mut Vec<Command>) {
        let field = search_field(ui, &mut self.looking.text, t("Search messages…"), None);
        if std::mem::take(&mut self.looking.focus) { field.request_focus(); }
        let mut query = None;
        let old = egui::Id::unique("old-searches");
        // The field lets go of the keyboard before a click on one of them is over.
        let over = ui.data(|d| d.get_temp::<Rect>(old)).is_some_and(|r| ui.rect_contains_pointer(r) || ui.ctx().pointer_latest_pos().is_some_and(|at| r.contains(at)));
        let wanted = !state.settings.searches.is_empty() && self.looking.text.is_empty() && (field.has_focus() || over);
        if !wanted { ui.data_mut(|d| d.remove::<Rect>(old)); }
        if wanted {
            let shown = egui::Popup::from_response(&field).id(old).open(true).close_behavior(egui::PopupCloseBehavior::IgnoreClicks).kind(egui::PopupKind::Menu).show(|ui| {
                ui.set_min_width(field.rect.width());
                menu_title(ui, t("Recent searches"));
                for old in &state.settings.searches { if item(ui, Icon::Time, old, palette(ui.ctx()).text).clicked() { query = Some(old.clone()); } }
                if item(ui, Icon::Trash, t("Clear"), palette(ui.ctx()).text).clicked() { out.push(Command::Configure(crate::settings::Settings { searches: Vec::new(), ..state.settings.clone() })); }
            });
            if let Some(shown) = shown { ui.data_mut(|d| d.insert_temp(old, shown.response.rect)); }
        }
        if let Some(old) = &query { self.looking.text.clone_from(old); }
        if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) { query = Some(self.looking.text.trim().to_owned()); }
        if let Some(query) = query.filter(|q| !q.is_empty()) {
            let mut changed = state.settings.clone();
            changed.searches.retain(|s| *s != query);
            changed.searches.insert(0, query);
            changed.searches.truncate(8);
            if changed.searches != state.settings.searches { out.push(Command::Configure(changed)); }
            self.seek(room, out);
        }
    }

    fn seek(&mut self, room: &RoomRow, out: &mut Vec<Command>) {
        self.looking.open = true;
        out.push(Command::Search { query: self.looking.text.trim().to_owned(), room: (!self.looking.everywhere).then(|| room.id.clone()) });
    }

    /// What was found, in place of the conversation.
    pub(super) fn found(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let search = &state.search;
        Panel::top("search-bar").exact_size(64.0).frame(Frame::new().fill(p.page).inner_margin(Margin::symmetric(16, 0))).show(ui, |ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            if icon_colored(ui, Icon::Close, t("Cancel"), 32.0, false, p.alert, p.alert).clicked() { self.looking.open = false; }
            if text_button(ui, if self.looking.everywhere { t("Search this room") } else { t("Search all rooms") }) { self.looking.everywhere ^= true; self.seek(room, out); }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let (spot, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                icon::paint(ui.painter(), spot, Icon::Search, p.muted);
                if search.running { spinner(ui); ui.label(t("Searching…")); }
                else {
                    let count = search.results.len();
                    let words = if count == 1 { tf("1 result found for “{}”", &[&search.query]) } else { tf("{} results found for “{}”", &[&count.to_string(), &search.query]) };
                    ui.add(egui::Label::new(words).truncate());
                }
            });
        }));
        if !search.running && search.results.is_empty() { ui.vertical_centered(|ui| { ui.add_space(48.0); ui.label(RichText::new(t("No results")).size(17.0).family(theme::bold_family())); }); return; }
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, 72.0, search.results.len(), |ui, range| for found in &search.results[range] {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::click());
            let words = found.text.lines().next().unwrap_or_default();
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, words));
            if response.hovered() || response.has_focus() { ui.painter().rect_filled(rect, 0, p.hover); }
            let member = state.members.iter().find(|m| m.user_id == found.sender);
            let name = member.map_or(found.sender.as_str(), |m| &m.name);
            paint_avatar(ui, Rect::from_min_size(rect.min + vec2(18.0, 14.0), vec2(30.0, 30.0)), &found.sender, name, member.and_then(|m| m.avatar.as_deref()), pics);
            let left = rect.left() + 64.0;
            let wide = line(ui, egui::pos2(left, rect.top() + 24.0), rect.width() - 190.0, &bidi::line(name), FontId::new(15.0, theme::bold_family()), theme::tile(&found.sender, ui.visuals().dark_mode).1);
            if self.looking.everywhere && let Some(r) = state.rooms.iter().find(|r| r.id == found.room) { line(ui, egui::pos2(left + wide + 8.0, rect.top() + 24.0), rect.width() - 250.0 - wide, &bidi::line(&r.name), FontId::proportional(13.0), p.muted); }
            ui.painter().text(egui::pos2(rect.right() - 16.0, rect.top() + 24.0), Align2::RIGHT_CENTER, when(found.time_ms), FontId::proportional(12.0), p.muted);
            let mut job = marked(words, &search.query, p.text, p.tint, p.accent);
            job.wrap = egui::text::TextWrapping::truncate_at_width(rect.right() - left - 16.0);
            let text = ui.painter().layout_job(job);
            ui.painter().galley(egui::pos2(left, rect.top() + 36.0), text, p.text);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.looking.open = false; out.push(Command::OpenAt { room: found.room.clone(), event_id: found.event_id.clone() }); }
        });
    }

    fn thread_row(&self, ui: &mut Ui, thread: &ThreadRow, state: &State, pics: &mut Pictures) -> bool {
        let p = palette(ui.ctx());
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 92.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &thread.text));
        if !ui.is_rect_visible(rect) { return response.clicked(); }
        if response.hovered() || response.has_focus() { ui.painter().rect_filled(rect.shrink2(vec2(8.0, 2.0)), 8, p.hover); }
        let member = state.members.iter().find(|m| m.user_id == thread.sender);
        let name = member.map_or(thread.sender.as_str(), |m| &m.name);
        paint_avatar(ui, Rect::from_min_size(rect.min + vec2(16.0, 14.0), vec2(30.0, 30.0)), &thread.sender, name, member.and_then(|m| m.avatar.as_deref()), pics);
        let left = rect.left() + 58.0;
        let wide = rect.right() - left - 16.0;
        line(ui, egui::pos2(left, rect.top() + 22.0), wide - 60.0, &bidi::line(name), FontId::new(15.0, theme::bold_family()), theme::tile(&thread.sender, ui.visuals().dark_mode).1);
        ui.painter().text(egui::pos2(rect.right() - 16.0, rect.top() + 22.0), Align2::RIGHT_CENTER, when(thread.time_ms), FontId::proportional(12.0), p.muted);
        line(ui, egui::pos2(left, rect.top() + 44.0), wide, &bidi::line(thread.text.lines().next().unwrap_or_default()), FontId::proportional(15.0), p.text);
        icon::paint(ui.painter(), Rect::from_center_size(egui::pos2(left + 9.0, rect.top() + 69.0), vec2(18.0, 18.0)), Icon::ThreadsSolid, p.muted);
        let count = if thread.replies == 1 { t("1 reply").to_owned() } else { tf("{} replies", &[&thread.replies.to_string()]) };
        line(ui, egui::pos2(left + 26.0, rect.top() + 69.0), wide - 26.0, &count, FontId::new(13.0, theme::medium_family()), p.muted);
        ui.painter().hline(rect.shrink2(vec2(16.0, 0.0)).x_range(), rect.bottom(), Stroke::new(1.0, p.hover));
        response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    /// What the room is about, and the way to everything else in it.
    fn about(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            Frame::new().inner_margin(Margin { left: 16, right: 16, top: 20, bottom: 4 }).show(ui, |ui| ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                avatar(ui, &room.id, &room.name, state.face(room), 80.0, pics);
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(bidi::line(&room.name)).size(24.0).family(theme::bold_family())).wrap());
                let details = Some(&state.details).filter(|d| d.room == room.id);
                if let Some(alias) = details.and_then(|d| d.main_alias.as_ref()) { ui.add(egui::Label::new(RichText::new(alias).color(p.muted)).truncate()); }
                ui.add_space(8.0);
                let mut badges = Vec::new();
                if room.public && !room.direct { badges.push((Icon::Public, t("Public room"), p.hint, p.link)); }
                badges.push(if room.encrypted { (Icon::LockSolid, t("Encrypted"), p.tint, p.accent) } else { (Icon::LockOff, t("Not encrypted"), p.hint, p.link) });
                match details.map(|d| d.history.as_str()) { Some("shared") if room.encrypted => badges.push((Icon::Time, t("New members see history"), p.hint, p.link)), Some("world_readable") => badges.push((Icon::People, t("Anyone can see history"), p.hint, p.link)), _ => {} }
                let widths: Vec<f32> = badges.iter().map(|b| ui.painter().layout_no_wrap(b.1.to_owned(), FontId::new(13.0, theme::medium_family()), p.text).size().x + 44.0).collect();
                let whole = widths.iter().sum::<f32>() + 8.0 * (badges.len() - 1) as f32;
                if whole < ui.available_width() { ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 8.0; ui.add_space((ui.available_width() - whole) / 2.0); for (icon, label, fill, color) in badges { pill(ui, Some(icon), label, fill, color); } }); }
                else { for (icon, label, fill, color) in badges { pill(ui, Some(icon), label, fill, color); } }
                ui.add_space(10.0);
                if room.topic.is_empty() {
                    if text_button(ui, t("Add topic")) { self.room_settings(room, state, room::Tab::General, out); }
                } else {
                    let long = room.topic.chars().count() > 90 || room.topic.lines().count() > 2;
                    let mut job = egui::text::LayoutJob::simple(room.topic.clone(), FontId::proportional(15.0), p.muted, ui.available_width());
                    if !self.looking.topic { job.wrap.max_rows = 2; }
                    let topic = ui.add(egui::Label::new(job).sense(Sense::click()));
                    if long && (topic.clicked() || icon_button(ui, if self.looking.topic { Icon::Up } else { Icon::Down }, t("Topic"), 24.0).clicked()) { self.looking.topic ^= true; }
                }
            }));
            separator(ui);
            ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let more = |ui: &Ui, row: &egui::Response, count: usize| {
                    let right = row.rect.right_center() - vec2(16.0, 0.0);
                    if count > 0 { ui.painter().text(right - vec2(26.0, 0.0), Align2::RIGHT_CENTER, count, FontId::proportional(14.0), p.muted); }
                    if row.hovered() { icon::paint(ui.painter(), Rect::from_center_size(right - vec2(8.0, 0.0), vec2(20.0, 20.0)), Icon::Right, p.faint); }
                };
                let mut favourite = room.favourite;
                if switch_row(ui, Some(Icon::Star), t("Favourite"), &mut favourite) { out.push(Command::Favourite { room: room.id.clone(), on: favourite }); }
                if item(ui, Icon::PersonAdd, t("Invite"), p.text).clicked() { self.dialog = Dialog::Invite { room: room.id.clone(), who: String::new() }; }
                separator(ui);
                let people = item(ui, Icon::People, t("People"), p.text);
                people.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} {}", t("People"), room.members)));
                more(ui, &people, room.members as usize);
                if people.clicked() { self.beside(Side::Members, room, state, out); }
                for (icon, label, side, count) in [(Icon::Threads, t("Threads"), Side::Threads, 0), (Icon::Pin, t("Pinned messages"), Side::Pinned, room.pinned.len()), (Icon::File, t("Files"), Side::Files, 0), (Icon::Extensions, t("Extensions"), Side::Extensions, 0)] {
                    let row = item(ui, icon, label, p.text);
                    more(ui, &row, count);
                    if row.clicked() { self.beside(side, room, state, out); if side == Side::Extensions { out.push(Command::Room { room: room.id.clone(), action: Action::Load }); } }
                }
                separator(ui);
                if item(ui, Icon::Link, t("Copy link"), p.text).clicked() { out.push(Command::Room { room: room.id.clone(), action: Action::CopyLink }); }
                let polls = item(ui, Icon::Poll, t("Polls"), p.text);
                more(ui, &polls, 0);
                if polls.clicked() { self.beside(Side::Polls, room, state, out); }
                if item(ui, Icon::Time, t("Go to a date"), p.text).clicked() { self.dialog = Dialog::Date(String::new()); }
                if item(ui, Icon::Export, t("Export Chat"), p.text).clicked() { self.dialog = Dialog::Export { format: Default::default(), media: false }; }
                if item(ui, Icon::Settings, t("Settings"), p.text).clicked() { self.room_settings(room, state, room::Tab::General, out); }
                if state.settings.developer && item(ui, Icon::Labs, t("Developer tools"), p.text).clicked() { self.dialog = Dialog::tools(); }
                separator(ui);
                if item(ui, Icon::Alert, t("Report room"), p.alert).clicked() { self.dialog = Dialog::Report { event_id: None, reason: String::new() }; }
                if item(ui, Icon::Leave, t("Leave room"), p.alert).clicked() { self.dialog = Dialog::Leave(room.id.clone()); }
                ui.add_space(24.0);
            });
        });
    }

    fn members(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let wanted = self.looking.people.trim().to_lowercase();
        let shown: Vec<_> = state.members.iter().filter(|m| wanted.is_empty() || m.name.to_lowercase().contains(&wanted) || m.user_id.to_lowercase().contains(&wanted)).collect();
        Frame::new().inner_margin(Margin { left: 16, right: 16, top: 16, bottom: 8 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if labelled(ui, Icon::PersonAdd, t("Invite"), 0.0, true) { self.dialog = Dialog::Invite { room: room.id.clone(), who: String::new() }; }
                search_field(ui, &mut self.looking.people, t("Filter People…"), None);
            });
            let count = if wanted.is_empty() { room.members.max(shown.iter().filter(|m| !m.invited).count() as u64) } else { shown.len() as u64 };
            ui.label(RichText::new(if count == 1 { t("1 member").to_owned() } else { tf("{} members", &[&count.to_string()]) }).small().color(p.muted));
        });
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, 56.0, shown.len(), |ui, range| for m in &shown[range] {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &m.name));
            if response.hovered() || response.has_focus() { ui.painter().rect_filled(rect, 0, p.hover); }
            ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.hover));
            let face = Rect::from_center_size(rect.left_center() + vec2(32.0, 0.0), vec2(32.0, 32.0));
            paint_avatar(ui, face, &m.user_id, &m.name, m.avatar.as_deref(), pics);
            let presence = state.presence.get(&m.user_id);
            if let Some(presence) = presence { dot(ui, face, presence, if response.hovered() { p.hover } else { p.side }); }
            let mut end = rect.right() - 12.0;
            let role = if m.invited { t("Invited") } else { role(m.power) };
            if !role.is_empty() {
                let text = ui.painter().layout_no_wrap(role.to_owned(), FontId::proportional(13.0), p.muted);
                end -= text.size().x;
                ui.painter().galley(egui::pos2(end, rect.center().y - text.size().y / 2.0), text, p.muted);
                ui.interact(Rect::from_min_max(egui::pos2(end, rect.top()), rect.right_bottom()), response.id.with("role"), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, role));
                if m.invited { end -= 24.0; icon::paint(ui.painter(), Rect::from_center_size(egui::pos2(end + 10.0, rect.center().y), vec2(20.0, 20.0)), Icon::MailSolid, p.faint); }
                end -= 8.0;
            }
            let good = state.trusted.contains(&m.user_id);
            // When they were last around, below the name.
            let words = presence.map(around);
            let high = rect.center().y - if words.is_some() { 9.0 } else { 0.0 };
            let left = face.right() + 12.0;
            let wide = line(ui, egui::pos2(left, high), end - left - if good { 24.0 } else { 0.0 }, &bidi::line(&m.name), FontId::new(15.0, theme::medium_family()), p.text);
            if good { mark_trusted(ui, Rect::from_center_size(egui::pos2(left + wide + 13.0, high), vec2(16.0, 16.0)), response.id); }
            if let Some(words) = words { line(ui, egui::pos2(left, rect.center().y + 10.0), end - left, &words, FontId::proportional(12.0), p.muted); }
            let response = response.on_hover_text(presence.map_or_else(|| m.user_id.clone(), |p| format!("{}\n{} {}", m.user_id, around(p), p.said)));
            if response.clicked() { self.looking.person = m.user_id.clone(); self.side = Side::Person; }
            response.context_menu(|ui| { ui.set_min_width(240.0); self.person_actions(ui, m, state, out); });
        });
    }

    /// Who somebody is. Returns whether the card should close.
    pub(super) fn person(&mut self, ui: &mut Ui, id: &str, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) -> bool {
        let p = palette(ui.ctx());
        let found = state.members.iter().chain(&state.people_found).find(|m| m.user_id == *id).cloned().unwrap_or_else(|| MemberRow { user_id: id.into(), name: id.into(), ..MemberRow::default() });
        let mut done = false;
        Frame::new().inner_margin(Margin { left: 16, right: 16, top: 20, bottom: 4 }).show(ui, |ui| ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let size = (ui.available_width() * 0.36).clamp(80.0, 120.0);
            let face = avatar(ui, id, &found.name, found.avatar.as_deref(), size, pics);
            let presence = state.presence.get(id);
            if let Some(presence) = presence { dot(ui, face.rect.shrink(size * 0.06), presence, p.page); }
            ui.add_space(8.0);
            ui.add(egui::Label::new(RichText::new(bidi::line(&found.name)).size(20.0).family(theme::bold_family())).wrap());
            if let Some(presence) = presence {
                ui.label(RichText::new(around(presence)).color(if presence.state == Around::Offline { p.muted } else { p.accent }));
                if !presence.said.is_empty() { ui.add(egui::Label::new(&*presence.said).wrap()); }
            }
            // Asked once each time this opens.
            let asked = egui::Id::unique("zone-asked");
            if ui.data(|d| d.get_temp::<String>(asked)).as_deref() != Some(id) { ui.data_mut(|d| d.insert_temp(asked, id.to_owned())); out.push(Command::AskZone(id.into())); }
            if let Some(zone) = state.zones.get(id).and_then(|z| z.parse::<chrono_tz::Tz>().ok()) {
                let there = chrono::Utc::now().with_timezone(&zone);
                ui.label(RichText::new(tf("Local time: {}", &[&there.format(if state.settings.clock_24h { "%H:%M" } else { "%I:%M %p" }).to_string()])).small().color(p.muted)).on_hover_text(zone.name());
            }
            ui.horizontal(|ui| {
                let wide = ui.painter().layout_no_wrap(id.to_owned(), FontId::proportional(15.0), p.muted).size().x.min(ui.available_width() - 40.0);
                ui.add_space(((ui.available_width() - wide - 32.0) / 2.0).max(0.0));
                ui.scope(|ui| { ui.set_max_width(wide + 2.0); ui.add(egui::Label::new(RichText::new(id).color(p.muted)).truncate().selectable(true)); });
                if icon_button(ui, Icon::Copy, t("Copy"), 24.0).clicked() { ui.ctx().copy_text(id.into()); }
            });
            ui.add_space(6.0);
            if state.trusted.contains(id) { pill(ui, Some(Icon::Verified), t("Verified"), p.tint, p.accent).on_hover_text(t("You verified this person's keys.")); }
            else if id != state.me.user_id && text_button(ui, t("Verify User")) { out.push(Command::Verify(Some(id.into()))); done = true; }
        }));
        separator(ui);
        ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            done |= self.person_actions(ui, &found, state, out);
            ui.add_space(24.0);
        });
        done
    }

    /// What can be done about someone in the open room. Returns whether that is all that was wanted.
    pub(super) fn person_actions(&mut self, ui: &mut Ui, m: &MemberRow, state: &State, out: &mut Vec<Command>) -> bool {
        let p = palette(ui.ctx());
        let user = &m.user_id;
        let me = *user == state.me.user_id;
        let here = state.members.iter().any(|m| m.user_id == *user);
        let mine = state.members.iter().find(|m| m.user_id == state.me.user_id).map_or(0, |m| m.power);
        let mut done = false;
        if !me && item(ui, Icon::Chat, t("Send message"), p.text).clicked() {
            match state.rooms.iter().find(|r| r.direct && r.partner.as_ref() == Some(user)) { Some(r) => self.open(r.id.clone(), out), None => out.push(Command::StartDirect(user.clone())) }
            done = true;
        }
        if here && let Some(id) = state.timeline.rows.iter().rev().find_map(|r| match r { Row::Message(m) if m.read_by.contains(user) => m.event_id.clone(), _ => None }) && item(ui, Icon::Check, t("Jump to read receipt"), p.text).clicked() { out.push(Command::OpenAt { room: state.timeline.room.clone(), event_id: id }); done = true; }
        if here && item(ui, Icon::Mention, t("Mention"), p.text).clicked() { self.main.mention(&m.name, user); done = true; }
        if !me && !here && !state.timeline.room.is_empty() && item(ui, Icon::PersonAdd, t("Invite"), p.text).clicked() { out.push(Command::Invite { room: state.timeline.room.clone(), user: user.clone() }); done = true; }
        if item(ui, Icon::Share, t("Share profile"), p.text).clicked() { ui.ctx().copy_text(format!("https://matrix.to/#/{user}")); done = true; }
        if here && mine >= 50 && (me || mine > m.power) {
            separator(ui);
            menu_title(ui, t("Role in this room"));
            for (value, name) in [(100, t("Admin")), (50, t("Moderator")), (0, t("Member"))] { if value <= mine && choice(ui, m.power == value, name) && m.power != value { self.dialog = Dialog::Role { user: user.clone(), value, own: me }; ui.close(); } }
            if !me {
                separator(ui);
                if item(ui, Icon::Leave, t("Remove from room"), p.alert).clicked() { self.dialog = Dialog::Kick { user: user.clone(), reason: String::new(), ban: false }; ui.close(); }
                if item(ui, Icon::Alert, t("Ban from room"), p.alert).clicked() { self.dialog = Dialog::Kick { user: user.clone(), reason: String::new(), ban: true }; ui.close(); }
                if item(ui, Icon::Trash, t("Remove messages"), p.alert).clicked() { self.dialog = Dialog::Sweep(user.clone()); ui.close(); }
            }
        }
        if !me {
            separator(ui);
            let ignored = state.account.ignored.contains(user);
            if item(ui, Icon::Block, if ignored { t("Unignore") } else { t("Ignore") }, p.alert).clicked() { out.push(Command::Account(crate::backend::account::Action::Ignore { user: user.clone(), on: !ignored })); done = true; }
        }
        if done { ui.close(); }
        done
    }
}

pub(super) fn role(power: i64) -> &'static str { if power >= 100 { t("Admin") } else if power >= 50 { t("Moderator") } else { "" } }

/// One of the round grey buttons above a panel.
pub(super) fn shut(ui: &mut Ui, icon: Icon, label: &str) -> bool {
    let p = palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let over = response.hovered() || response.has_focus();
    ui.painter().circle_filled(rect.center(), 14.0, if over { p.raised } else { p.hover });
    icon::paint(ui.painter(), icon::within(rect, 20.0), icon, if over { p.text } else { p.muted });
    response.on_hover_text(label).clicked()
}

/// The name of a panel, the button that closes it, and one that goes back. Tells which was pressed.
pub(super) fn title(ui: &mut Ui, text: &str, back: bool) -> (bool, bool) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let closed = shut(ui, Icon::Close, t("Close"));
        let went = ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let went = back && shut(ui, Icon::Back, t("Back"));
            ui.add(egui::Label::new(RichText::new(text).family(theme::medium_family()).color(palette(ui.ctx()).muted)).truncate());
            went
        }).inner;
        (closed, went)
    }).inner
}

/// Two lines of text behind an icon, which can be clicked.
fn row(ui: &mut Ui, icon: Icon, title: &str, detail: &str) -> bool {
    let p = palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    if ui.is_rect_visible(rect) {
        if response.hovered() || response.has_focus() { ui.painter().rect_filled(rect, 0, p.hover); }
        let spot = Rect::from_center_size(rect.left_center() + vec2(34.0, 0.0), vec2(36.0, 36.0));
        ui.painter().circle_filled(spot.center(), 18.0, p.hover);
        icon::paint(ui.painter(), icon::within(spot, 20.0), icon, p.muted);
        let (left, wide) = (rect.left() + 64.0, rect.width() - 80.0);
        line(ui, egui::pos2(left, rect.center().y - 9.0), wide, &bidi::line(title.lines().next().unwrap_or_default()), FontId::new(15.0, theme::medium_family()), p.text);
        line(ui, egui::pos2(left, rect.center().y + 11.0), wide, &bidi::line(detail), FontId::proportional(13.0), p.muted);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.hover));
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Text in which the words that were looked for stand out.
fn marked(text: &str, query: &str, color: Color32, back: Color32, front: Color32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let usual = egui::TextFormat::simple(FontId::proportional(15.0), color);
    let found = egui::TextFormat { background: back, ..egui::TextFormat::simple(FontId::new(15.0, theme::bold_family()), front) };
    for piece in text.split_inclusive(|c: char| !c.is_alphanumeric()) {
        let hit = words.iter().any(|w| piece.to_lowercase().starts_with(w.as_str()));
        job.append(piece, 0.0, if hit { found.clone() } else { usual.clone() });
    }
    job
}
