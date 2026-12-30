//! The spaces at the edge and the list of conversations.
use super::*;
use crate::backend::{common::Action as Shared, rooms::Action as InRoom};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Filter { #[default] All, Unread, People, Rooms, Favourites, Mentions, Invites }

/// What the list keeps in mind between two pictures.
#[derive(Default)]
pub(super) struct List {
    pub space: Option<String>, pub filter: Filter,
    /// Filters that didn't fit into one line are shown as well.
    more: bool,
    /// Spaces whose own spaces are shown below them.
    opened: std::collections::HashSet<String>,
    /// Where the list should go.
    goal: Option<f32>,
}

/// How much is new in some rooms: messages that notify, and whether there is anything at all.
fn news<'a>(rooms: impl Iterator<Item = &'a RoomRow>) -> (u64, bool) {
    rooms.filter(|r| !r.muted).fold((0, false), |(count, any), r| {
        let invited = u64::from(r.membership == Membership::Invited);
        (count + r.unread + invited, any || r.marked_unread || r.unread + invited > 0)
    })
}

/// A number, or a dot where there is nothing to count.
pub(super) fn counter(ui: &Ui, right: egui::Pos2, count: u64, back: Color32, fill: Color32) -> f32 {
    let p = palette(ui.ctx());
    let text = ui.painter().layout_no_wrap(if count > 99 { "99+".into() } else { count.to_string() }, FontId::new(12.0, theme::bold_family()), p.on_accent);
    let badge = Rect::from_min_size(right - vec2((text.size().x + 12.0).max(20.0), 10.0), vec2((text.size().x + 12.0).max(20.0), 20.0));
    if back != Color32::TRANSPARENT { ui.painter().rect_filled(badge.expand(2.0), 12, back); }
    ui.painter().rect_filled(badge, 10, fill);
    ui.painter().galley(badge.center() - text.size() / 2.0, text, p.on_accent);
    badge.width()
}

impl Interface {
    pub(super) fn rail(&mut self, ui: &mut Ui, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let wide = state.settings.wide_rail;
        ui.spacing_mut().item_spacing.y = 8.0;
        let name = if state.me.name.is_empty() { &state.me.user_id } else { &state.me.name };
        let (rect, me) = ui.allocate_exact_size(vec2(if wide { ui.available_width() } else { 40.0 }, 36.0), Sense::click());
        me.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("User menu")));
        let face = Rect::from_min_size(rect.min + vec2(2.0, 0.0), vec2(36.0, 36.0));
        paint_avatar(ui, face, &state.me.user_id, name, state.me.avatar.as_deref(), pics);
        if let Some(presence) = state.presence.get(&state.me.user_id) { dot(ui, face, presence, p.rail); }
        if wide { line(ui, egui::pos2(face.right() + 10.0, rect.center().y), rect.right() - face.right() - 34.0, &bidi::line(name), FontId::new(16.0, theme::bold_family()), p.text); }
        let me = me.on_hover_text(name);
        egui::Popup::menu(&me).align(egui::RectAlign::RIGHT_START).gap(12.0).show(|ui| self.user_menu(ui, state, name, pics, out));
        self.widen(ui, rect, state, out);
        ui.add_space(8.0);

        let foot = 40.0 * 2.0 + 8.0;
        ScrollArea::vertical().max_height((ui.available_height() - foot - 8.0).max(48.0)).auto_shrink([false, true]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            // The counters reach over the edge.
            ui.set_clip_rect(ui.clip_rect().expand2(vec2(10.0, 8.0)));
            ui.spacing_mut().item_spacing.y = 8.0;
            let elsewhere: std::collections::HashSet<&String> = state.space_children.values().flatten().collect();
            let home = place(ui, t("Home"), wide, self.list.space.is_none(), 0.0, news(state.rooms.iter().filter(|r| !r.is_space && (state.settings.home_all || !elsewhere.contains(&r.id)))), None, |ui, rect| {
                ui.painter().rect_filled(rect, 8, p.hover);
                icon::paint(ui.painter(), icon::within(rect, 20.0), Icon::Home, p.muted);
            }).0;
            if home.clicked() { self.list.space = None; }
            home.context_menu(|ui| {
                let mut all = state.settings.home_all;
                if switch_row(ui, Some(Icon::Home), t("Show all rooms"), &mut all) { out.push(Command::Configure(crate::settings::Settings { home_all: all, ..state.settings.clone() })); }
            });
            for space in state.rooms.iter().filter(|r| r.is_space && r.membership == Membership::Joined && !state.space_children.iter().any(|(id, below)| below.contains(&r.id) && state.rooms.iter().any(|s| s.id == *id && s.is_space))) {
                self.branch(ui, space, 0, wide, state, pics, out);
            }
            let (new, _) = place(ui, t("Create a space"), wide, false, 0.0, (0, false), None, |ui, rect| icon::paint(ui.painter(), icon::within(rect, 20.0), Icon::Plus, p.text));
            if new.clicked() { self.dialog = Dialog::NewRoom { name: String::new(), topic: String::new(), encrypted: false, public: false, space: true, video: false }; }
        });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let settings = place(ui, t("Quick settings"), wide, false, 0.0, (0, false), None, |ui, rect| icon::paint(ui.painter(), icon::within(rect, 24.0), Icon::SettingsSolid, p.muted)).0;
            egui::Popup::menu(&settings).align(egui::RectAlign::RIGHT_END).gap(12.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.quick_settings(ui, state, out));
            self.threads_button(ui, state, pics, out);
        });
    }

    /// The small button at the edge that shows the names of the spaces, or hides them.
    fn widen(&mut self, ui: &mut Ui, me: Rect, state: &State, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let panel = ui.max_rect().expand2(vec2(14.0, 14.0));
        let spot = Rect::from_center_size(egui::pos2(panel.right() - 10.0, me.center().y), vec2(18.0, 18.0));
        let wide = state.settings.wide_rail;
        let response = ui.interact(spot, ui.scope_id().with("widen"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if wide { t("Collapse") } else { t("Expand") }));
        if ui.rect_contains_pointer(panel) || response.has_focus() {
            ui.painter().circle_filled(spot.center(), 9.0, p.faint);
            icon::paint(ui.painter(), spot.shrink(1.0), if wide { Icon::Back } else { Icon::Right }, p.page);
        }
        if response.clicked() { out.push(Command::Configure(crate::settings::Settings { wide_rail: !wide, ..state.settings.clone() })); }
    }

    /// A space, and the ones in it if they are wanted.
    #[expect(clippy::too_many_arguments)]
    fn branch(&mut self, ui: &mut Ui, space: &RoomRow, depth: usize, wide: bool, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let below = state.space_children.get(&space.id).map_or(&[][..], Vec::as_slice);
        let inner: Vec<&RoomRow> = if wide && depth < 6 { state.rooms.iter().filter(|r| r.is_space && r.membership == Membership::Joined && below.contains(&r.id)).collect() } else { Vec::new() };
        let opened = self.list.opened.contains(&space.id);
        let rooms = news(state.rooms.iter().filter(|r| !r.is_space && below.contains(&r.id)));
        let (response, arrow) = place(ui, &space.name, wide, self.list.space.as_ref() == Some(&space.id), depth as f32 * 16.0, rooms, (!inner.is_empty()).then_some(opened), |ui, rect| paint_face(ui, rect, 8.0, &space.id, &space.name, space.avatar.as_deref(), pics));
        if arrow { if !self.list.opened.remove(&space.id) { self.list.opened.insert(space.id.clone()); } }
        else if response.clicked() { self.list.space = Some(space.id.clone()); }
        response.context_menu(|ui| self.space_menu(ui, space, state, true, out));
        if opened { for space in inner { self.branch(ui, space, depth + 1, wide, state, pics, out); } }
    }

    fn user_menu(&mut self, ui: &mut Ui, state: &State, name: &str, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        ui.set_width(300.0);
        ui.vertical_centered(|ui| {
            ui.add_space(16.0);
            avatar(ui, &state.me.user_id, name, state.me.avatar.as_deref(), 64.0, pics);
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(bidi::line(name)).size(17.0).family(theme::bold_family())).truncate());
            ui.add(egui::Label::new(RichText::new(&state.me.user_id).color(p.muted)).truncate());
            ui.add_space(8.0);
        });
        separator(ui);
        if item(ui, Icon::Devices, t("Link new device"), p.text).clicked() { self.show_settings(preferences::Page::sessions(state), out); out.push(Command::Account(crate::backend::account::Action::LoadDevices)); ui.close(); }
        if item(ui, Icon::Lock, t("Security & Privacy"), p.text).clicked() { self.show_settings(preferences::Page::security(state), out); ui.close(); }
        if item(ui, Icon::People, t("Other accounts"), p.text).clicked() { self.dialog = Dialog::Profiles { known: crate::profiles::names(), current: crate::profiles::current(), name: String::new() }; ui.close(); }
        if item(ui, Icon::Keyboard, t("Commands and shortcuts"), p.text).clicked() { self.dialog = Dialog::Help; ui.close(); }
        if item(ui, Icon::Settings, t("All settings"), p.text).clicked() { self.show_settings(preferences::Page::open(state), out); ui.close(); }
    }

    fn quick_settings(&mut self, ui: &mut Ui, state: &State, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        ui.set_width(270.0);
        let mut settings = state.settings.clone();
        Frame::new().inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.label(RichText::new(t("Quick settings")).size(17.0).family(theme::bold_family()));
            if ui.add(egui::Button::new(t("All settings")).min_size(vec2(ui.available_width(), 36.0))).clicked() { self.show_settings(preferences::Page::open(state), out); ui.close(); }
            ui.label(RichText::new(t("Theme")).small().color(p.muted));
            ui.horizontal(|ui| for (look, label) in [(Look::System, t("Match system")), (Look::Light, t("Light")), (Look::Dark, t("Dark"))] {
                if ui.add(egui::Button::new(label).small().selected(settings.look == look)).clicked() { settings.look = look; settings.colours.clear(); }
            });
            ui.checkbox(&mut settings.home_all, t("Show all rooms in Home")).on_hover_text(t("Otherwise rooms of your spaces are only listed there."));
        });
        if settings != state.settings { out.push(Command::Configure(settings)); }
    }

    /// From the rail this also offers to add something.
    fn space_menu(&mut self, ui: &mut Ui, space: &RoomRow, state: &State, rail: bool, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        ui.set_min_width(230.0);
        let browse = item(ui, Icon::Search, t("Manage & explore rooms"), p.text).clicked();
        if browse { self.dialog = Dialog::Space(space.id.clone()); out.push(Command::Room { room: space.id.clone(), action: InRoom::BrowseSpace }); ui.close(); }
        if item(ui, Icon::PersonAdd, t("Invite"), p.text).clicked() { self.dialog = Dialog::Invite { room: space.id.clone(), who: String::new() }; ui.close(); }
        if item(ui, Icon::Settings, t("Space settings"), p.text).clicked() { self.room_settings(space, state, room::Tab::General, out); ui.close(); }
        if rail {
            separator(ui);
            menu_title(ui, t("Add"));
            for (label, space) in [(t("Room"), false), (t("Space"), true)] {
                if item(ui, Icon::Plus, label, p.text).clicked() { self.dialog = Dialog::NewRoom { name: String::new(), topic: String::new(), encrypted: !space, public: false, space, video: false }; ui.close(); }
            }
        }
        separator(ui);
        if item(ui, Icon::Leave, t("Leave space"), p.alert).clicked() { self.dialog = Dialog::Leave(space.id.clone()); ui.close(); }
    }

    pub(super) fn rooms(&mut self, ui: &mut Ui, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        ui.spacing_mut().item_spacing.y = 0.0;
        Panel::top("room-search-row").exact_size(64.0).frame(Frame::new().inner_margin(Margin::symmetric(12, 0))).show(ui, |ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (rect, explore) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
            explore.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Explore rooms")));
            ui.painter().circle(rect.center(), 17.5, if explore.hovered() || explore.has_focus() { p.hover } else { p.side }, Stroke::new(1.0, p.border));
            icon::paint(ui.painter(), icon::within(rect, 20.0), Icon::Explore, p.text);
            if explore.on_hover_text(t("Explore rooms")).clicked() { self.dialog = Dialog::Directory { query: String::new(), server: String::new() }; out.push(Command::Browse { query: String::new(), server: String::new() }); }
            let (rect, search) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
            search.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Search")));
            let over = search.hovered() || search.has_focus();
            ui.painter().rect(rect, 18, if over { p.hover } else { p.side }, Stroke::new(1.0, if over { p.muted } else { p.border }), egui::StrokeKind::Inside);
            icon::paint(ui.painter(), Rect::from_center_size(rect.left_center() + vec2(24.0, 0.0), vec2(20.0, 20.0)), Icon::Search, p.muted);
            line(ui, rect.left_center() + vec2(42.0, 0.0), rect.width() - 110.0, t("Search"), FontId::proportional(15.0), p.muted);
            ui.painter().text(rect.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, if cfg!(target_os = "macos") { "⌘ K" } else { t("Ctrl K") }, FontId::proportional(14.0), p.muted);
            if search.clicked() { self.dialog = Dialog::spotlight(); }
        }));
        let space = self.list.space.as_ref().and_then(|id| state.rooms.iter().find(|r| r.id == *id));
        Frame::new().inner_margin(Margin { left: 12, right: 12, top: 12, bottom: 12 }).show(ui, |ui| { ui.set_height(28.0); ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let new = icon_button(ui, Icon::Plus, t("New conversation"), 28.0);
            egui::Popup::menu(&new).show(|ui| {
                ui.set_min_width(200.0);
                if item(ui, Icon::Chat, t("Start chat"), p.text).clicked() { self.dialog = Dialog::Direct(String::new()); ui.close(); }
                let fresh = |video| Dialog::NewRoom { name: String::new(), topic: String::new(), encrypted: true, public: false, space: false, video };
                if item(ui, Icon::Room, t("New room"), p.text).clicked() { self.dialog = fresh(false); ui.close(); }
                if item(ui, Icon::VideoOutline, t("New video room"), p.text).clicked() { self.dialog = fresh(true); ui.close(); }
                if state.common.sections.shown && item(ui, Icon::Section, t("New section"), p.text).clicked() { self.dialog = Dialog::Section { tag: None, name: String::new(), room: None }; ui.close(); }
                if item(ui, Icon::Link, t("Join by address"), p.text).clicked() { self.dialog = Dialog::Join(String::new()); ui.close(); }
            });
            let options = icon_button(ui, Icon::More, t("Room Options"), 28.0);
            egui::Popup::menu(&options).show(|ui| {
                use crate::settings::Order;
                ui.set_min_width(260.0);
                let mut settings = state.settings.clone();
                menu_title(ui, t("Sort"));
                for (order, label) in [(Order::Activity, t("Latest activity")), (Order::Unread, t("Unread first")), (Order::Alphabet, t("A-Z"))] { if choice(ui, settings.order == order, label) { settings.order = order; } }
                menu_title(ui, t("Appearance"));
                if ui.add_enabled_ui(!settings.compact, |ui| ticked(ui, settings.last_messages, t("Show message previews"))).inner { settings.last_messages ^= true; }
                let sections = &state.common.sections;
                if ticked(ui, sections.shown, t("Show sections")) { out.push(Command::Common(Shared::ShowSections(!sections.shown))); }
                if sections.shown && ticked(ui, sections.people, t("People in their own section")) { out.push(Command::Common(Shared::ShowPeople(!sections.people))); }
                if settings != state.settings { out.push(Command::Configure(settings)); }
            });
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let name = RichText::new(space.map_or(t("Home"), |r| &r.name)).size(20.0).family(theme::bold_family());
                ui.scope(|ui| { ui.set_max_width(ui.available_width() - if space.is_some() { 32.0 } else { 0.0 }); ui.add(egui::Label::new(name).truncate()); });
                if let Some(space) = space {
                    let more = icon_button(ui, Icon::Down, t("Open space menu"), 24.0);
                    egui::Popup::menu(&more).show(|ui| self.space_menu(ui, space, state, false, out));
                }
            });
        }); });
        self.filters(ui, state);

        let shown = visible(state, self.list.space.as_deref(), self.list.filter);
        if shown.is_empty() { self.nothing(ui, state); return; }
        let small = state.settings.compact;
        // One line for each then, with the usual pictures.
        let brief = small || !state.settings.last_messages;
        let height = if small { 40.0 } else { 52.0 };
        let lines: Vec<Entry> = if self.list.filter != Filter::All { shown.into_iter().map(Entry::Room).collect() } else { grouped(state, shown) };
        let tall = |entry: &Entry| if let Entry::Room(_) = entry { height } else { 40.0 };
        let area = ui.available_rect_before_wrap();
        let goal = self.list.goal.take();
        let mut scroll = ScrollArea::vertical().auto_shrink(false);
        if let Some(goal) = goal { scroll = scroll.vertical_scroll_offset(goal); }
        let view = scroll.show_viewport(ui, |ui, view| {
            let mut below = 0.0;
            for entry in &lines {
                let top = below;
                below += tall(entry);
                // Only what can be seen is worth the work.
                if below < view.top() || top > view.bottom() { ui.add_space(tall(entry)); continue; }
                match *entry {
                    Entry::Room(room) => self.room_row(ui, room, height, small, brief, state, pics, out),
                    Entry::Heading { tag, unread, .. } => self.heading(ui, tag, unread, state, out),
                }
            }
            ui.add_space(8.0);
            view
        }).inner;
        // The heading of what is in sight stays there.
        let (mut top, mut stuck, mut news) = (0.0, None, None);
        for entry in &lines {
            if let Entry::Heading { tag, unread, .. } = *entry && top < view.top() { stuck = Some((tag, unread, view.top())); }
            if let Entry::Room(room) = entry && top > view.bottom() - height / 2.0 && news.is_none() && !room.muted && (room.unread > 0 || room.membership == Membership::Invited) { news = Some(top); }
            top += tall(entry);
        }
        if let Some((tag, unread, _)) = stuck {
            let at = Rect::from_min_size(area.min, vec2(area.width(), 40.0));
            ui.painter().rect_filled(at.with_max_x(at.right() - 12.0), 0, p.side);
            ui.scope_builder(egui::UiBuilder::new().max_rect(at).id_salt("stuck"), |ui| self.heading(ui, tag, unread, state, out));
        }
        if let Some(top) = news && float(ui, area, Icon::ArrowDown, t("Unread messages")) { self.list.goal = Some(top - area.height() / 2.0); }
    }

    /// The pills above the list. What doesn't fit into one line waits behind an arrow.
    fn filters(&mut self, ui: &mut Ui, state: &State) {
        let p = palette(ui.ctx());
        let mut all = vec![(Filter::Unread, t("Unread")), (Filter::People, t("People")), (Filter::Rooms, t("Rooms"))];
        if !state.common.sections.shown { all.push((Filter::Favourites, t("Favourites"))); }
        all.extend([(Filter::Mentions, t("Mentions")), (Filter::Invites, t("Invites"))]);
        Frame::new().inner_margin(Margin { left: 12, right: 12, top: 0, bottom: 16 }).show(ui, |ui| {
            let sizes: Vec<_> = all.iter().map(|(_, label)| ui.painter().layout_no_wrap((*label).to_owned(), FontId::new(13.0, theme::medium_family()), p.text)).collect();
            let wide = |g: &std::sync::Arc<egui::Galley>| g.size().x + 18.0;
            let whole: f32 = sizes.iter().map(|g| wide(g) + 8.0).sum::<f32>() - 8.0;
            let (width, start) = (ui.available_width(), ui.cursor().min);
            let arrow = whole > width;
            let room = if arrow { width - 32.0 } else { width };
            let more = self.list.more && arrow;
            // The chosen one is always there.
            if arrow && !more && let Some(i) = all.iter().position(|f| f.0 == self.list.filter) { let chosen = all.remove(i); all.insert(0, chosen); }
            let mut at = start;
            let mut rows = 1.0;
            for (filter, label) in all {
                let on = self.list.filter == filter;
                let text = ui.painter().layout_no_wrap(label.to_owned(), FontId::new(13.0, theme::medium_family()), if on { p.page } else { p.text });
                let size = vec2(wide(&text), 28.0);
                if at.x + size.x > start.x + room { if !more { break; } at = egui::pos2(start.x, at.y + 36.0); rows += 1.0; }
                let rect = Rect::from_min_size(at, size);
                let response = ui.interact(rect, ui.scope_id().with(label), Sense::click());
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
                let over = response.hovered() || response.has_focus();
                let (fill, edge) = if on { (p.text, p.text) } else if over { (p.raised, p.field) } else { (p.side, p.border) };
                ui.painter().rect(rect, 14, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                ui.painter().galley(rect.center() - text.size() / 2.0, text, p.text);
                if response.clicked() { self.list.filter = if on { Filter::All } else { filter }; self.list.goal = Some(0.0); }
                at.x += size.x + 8.0;
            }
            if arrow {
                let spot = Rect::from_min_size(egui::pos2(start.x + width - 28.0, start.y), vec2(28.0, 28.0));
                let label = if more { t("Collapse filter list") } else { t("Expand filter list") };
                if ui.scope_builder(egui::UiBuilder::new().max_rect(spot), |ui| icon_button(ui, if more { Icon::Up } else { Icon::Down }, label, 28.0)).inner.clicked() { self.list.more = !more; }
            }
            ui.advance_cursor_after_rect(Rect::from_min_size(start, vec2(width, rows * 36.0 - 8.0)));
        });
    }

    /// What stands where rooms would be.
    fn nothing(&mut self, ui: &mut Ui, state: &State) {
        let p = palette(ui.ctx());
        let (title, more) = match self.list.filter {
            Filter::All => (t("No chats yet"), t("Get started by messaging someone or by creating a room")),
            Filter::Unread => (t("Congrats! You don’t have any unread messages"), ""),
            Filter::People => (t("You don’t have direct chats with anyone yet"), t("You can deselect filters in order to see your other chats")),
            Filter::Rooms | Filter::Favourites => (t("You’re not in any room yet"), t("You can deselect filters in order to see your other chats")),
            Filter::Mentions => (t("You don't have any unread mentions"), ""),
            Filter::Invites => (t("You don't have any unread invites"), ""),
        };
        if state.connection == Connection::Connecting && state.rooms.is_empty() { ui.vertical_centered(|ui| { ui.add_space(ui.available_height() * 0.3); spinner(ui); }); return; }
        let side = ui.available_width() / 6.0;
        Frame::new().inner_margin(Margin::symmetric(side as i8, 0)).show(ui, |ui| ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.add_space(ui.available_width() / 3.0);
            ui.label(RichText::new(title).size(17.0).family(theme::bold_family()));
            if !more.is_empty() { ui.label(RichText::new(more).small().color(p.muted)); }
            ui.add_space(8.0);
            let wide = ui.available_width();
            if self.list.filter == Filter::All {
                if labelled(ui, Icon::Chat, t("Start chat"), wide, false) { self.dialog = Dialog::Direct(String::new()); }
                if labelled(ui, Icon::Room, t("New room"), wide, false) { self.dialog = Dialog::NewRoom { name: String::new(), topic: String::new(), encrypted: true, public: false, space: false, video: false }; }
            } else if text_button(ui, if matches!(self.list.filter, Filter::Unread | Filter::People | Filter::Rooms | Filter::Favourites) { t("Show all chats") } else { t("See all activity") }) { self.list.filter = Filter::All; }
        }));
    }

    #[expect(clippy::too_many_arguments)]
    fn room_row(&mut self, ui: &mut Ui, room: &RoomRow, height: f32, small: bool, brief: bool, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &room.name));
        let open = state.timeline.room == room.id;
        // The buttons stay while the menu of one is open.
        let ids = ["more", "bell"].map(|n| response.id.with(n));
        let menu = ids.iter().any(|id| egui::Popup::is_id_open(ui.ctx(), id.with("popup"))) || egui::Popup::is_id_open(ui.ctx(), response.id.with("popup"));
        let over = ui.rect_contains_pointer(rect) || menu;
        let inside = rect.shrink2(vec2(12.0, if small { 2.0 } else { 4.0 }));
        let back = if open { p.raised } else if over || response.has_focus() { p.hover } else { p.side };
        if back != p.side { ui.painter().rect_filled(inside, 8, back); }
        if open { ui.painter().rect_filled(Rect::from_min_max(egui::pos2(rect.left(), inside.top() + 5.0), egui::pos2(rect.left() + 4.0, inside.bottom() - 5.0)), CornerRadius { nw: 0, sw: 0, ne: 4, se: 4 }, p.accent); }
        let side = if small { 24.0 } else { 32.0 };
        let face = Rect::from_center_size(inside.left_center() + vec2(8.0 + side / 2.0, 0.0), vec2(side, side));
        paint_avatar(ui, face, &room.id, &room.name, state.face(room), pics);
        self::sign(ui, face, room, state, back);

        let mut end = inside.right() - 8.0;
        let middle = rect.center().y;
        let joined = room.membership == Membership::Joined;
        let mut buttons = [None, None];
        if over {
            for (i, (icon, label)) in [(if room.muted { Icon::BellOffSolid } else { Icon::BellSolid }, t("Notification options")), (Icon::More, t("More Options"))].into_iter().enumerate() {
                if i == 0 && !joined { continue; }
                let spot = Rect::from_center_size(egui::pos2(end - 12.0, middle), vec2(24.0, 24.0));
                let button = ui.interact(spot, ids[1 - i], Sense::click());
                button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
                if button.hovered() || button.has_focus() || egui::Popup::is_id_open(ui.ctx(), button.id.with("popup")) { ui.painter().circle_filled(spot.center(), 12.0, if open { p.border } else { p.raised }); }
                icon::paint(ui.painter(), icon::within(spot, 18.0), icon, p.text);
                buttons[i] = Some(button.on_hover_text(label));
                end -= 28.0;
            }
        } else {
            let sign = |icon, color, end: &mut f32| { icon::paint(ui.painter(), Rect::from_center_size(egui::pos2(*end - 10.0, middle), vec2(20.0, 20.0)), icon, color); *end -= 24.0; };
            // From the right, so the last one in Element comes first.
            if room.muted { sign(Icon::BellOffSolid, p.faint, &mut end); }
            else if room.unread > 0 || room.mentions > 0 { end -= counter(ui, egui::pos2(end, middle), room.unread.max(room.mentions), Color32::TRANSPARENT, p.accent) + 4.0; }
            else if room.marked_unread { ui.painter().circle_filled(egui::pos2(end - 6.0, middle), 4.0, p.accent); end -= 16.0; }
            if room.mentions > 0 { sign(Icon::Mention, p.accent, &mut end); }
            if room.membership == Membership::Invited { sign(Icon::MailSolid, p.accent, &mut end); }
            if !room.in_call.is_empty() { sign(Icon::Video, p.accent, &mut end); }
        }
        let left = face.right() + 12.0;
        let unread = room.unread > 0 || room.mentions > 0 || room.marked_unread || !joined;
        let below = if brief { String::new() } else if !joined { room.inviter.as_ref().map_or_else(|| t("Invited").to_owned(), |who| tf("{} invited you", &[&named(state, who)])) } else { bidi::line(&room.preview).into_owned() };
        let font = FontId::new(15.0, if unread && !room.muted { theme::bold_family() } else { egui::FontFamily::Proportional });
        let good = room.partner.as_ref().is_some_and(|u| state.trusted.contains(u));
        let high = if below.is_empty() { middle } else { middle - 9.0 };
        let wide = line(ui, egui::pos2(left, high), end - left - if good { 22.0 } else { 4.0 }, &bidi::line(&room.name), font, p.text);
        if good { icon::badge(ui.painter(), Rect::from_center_size(egui::pos2(left + wide + 11.0, high), vec2(15.0, 15.0)), p.good); }
        if !below.is_empty() { line(ui, egui::pos2(left, middle + 10.0), end - left - 4.0, &below, FontId::proportional(13.0), p.muted); }
        if response.clicked() { self.open(room.id.clone(), out); }
        let [bell, more] = buttons;
        if let Some(bell) = bell { egui::Popup::menu(&bell).show(|ui| notify_menu(ui, room, out)); }
        if let Some(more) = more { egui::Popup::menu(&more).show(|ui| self.room_menu(ui, room, state, out)); }
        response.context_menu(|ui| self.room_menu(ui, room, state, out));
    }

    fn room_menu(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        ui.set_min_width(240.0);
        let id = room.id.clone();
        let joined = room.membership == Membership::Joined;
        if joined {
            let unread = room.marked_unread || room.unread > 0;
            if item(ui, if unread { Icon::MarkRead } else { Icon::MarkUnread }, if unread { t("Mark as read") } else { t("Mark as unread") }, p.text).clicked() { out.push(Command::MarkUnread { room: id.clone(), on: !unread }); ui.close(); }
            let (mut favourite, mut later) = (room.favourite, room.low_priority);
            if switch_row(ui, Some(Icon::Star), t("Favourited"), &mut favourite) { out.push(Command::Favourite { room: id.clone(), on: favourite }); }
            if switch_row(ui, Some(Icon::ArrowDown), t("Low priority"), &mut later) { out.push(Command::LowPriority { room: id.clone(), on: later }); }
            separator(ui);
            if item(ui, Icon::PersonAdd, t("Invite"), p.text).clicked() { self.dialog = Dialog::Invite { room: id.clone(), who: String::new() }; ui.close(); }
            if item(ui, Icon::Link, t("Copy link"), p.text).clicked() { out.push(Command::Room { room: id.clone(), action: InRoom::CopyLink }); ui.close(); }
            if state.common.sections.shown {
                let now = state.tags.get(&id);
                submenu(ui, Icon::ArrowUp, t("Move to"), |ui| {
                    for s in &state.common.sections.known { if ticked(ui, now == Some(&s.tag), &s.name) { out.push(Command::Common(Shared::PutInSection { room: id.clone(), tag: (now != Some(&s.tag)).then(|| s.tag.clone()) })); ui.close(); } }
                    if !state.common.sections.known.is_empty() { separator(ui); }
                    if item(ui, Icon::Section, t("New section"), p.text).clicked() { self.dialog = Dialog::Section { tag: None, name: String::new(), room: Some(id.clone()) }; ui.close(); }
                });
                if now.is_some() && item(ui, Icon::Close, t("Remove from section"), p.text).clicked() { out.push(Command::Common(Shared::PutInSection { room: id.clone(), tag: None })); ui.close(); }
            }
            separator(ui);
        }
        if item(ui, Icon::Leave, t("Leave room"), p.alert).clicked() { self.dialog = Dialog::Leave(id); ui.close(); }
    }

    /// The name of a section, which opens and closes it.
    fn heading(&mut self, ui: &mut Ui, tag: &str, unread: usize, state: &State, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let own = state.common.sections.known.iter().find(|s| s.tag == tag);
        let name = match tag { FAVOURITES => t("Favourites"), LATER => t("Low priority"), Sections::PEOPLE => t("People"), Sections::CHATS => t("Chats"), _ => own.map_or("", |s| &s.name) };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
        let closed = state.settings.closed.contains(tag);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tf("Toggle {} section", &[name])));
        let movable = state.common.sections.order.iter().any(|t| t == tag);
        let id = response.id.with("more");
        let over = ui.rect_contains_pointer(rect) || response.has_focus() || egui::Popup::is_id_open(ui.ctx(), id.with("popup"));
        let inside = rect.shrink2(vec2(12.0, 4.0));
        if over { ui.painter().rect_filled(inside, 8, p.hover); }
        // Closed ones still tell that something is new inside.
        let loud = closed && unread > 0;
        let color = if over || loud { p.text } else { p.muted };
        icon::paint(ui.painter(), Rect::from_center_size(inside.left_center() + vec2(14.0, 0.0), vec2(20.0, 20.0)), if closed { Icon::Right } else { Icon::Down }, color);
        line(ui, inside.left_center() + vec2(26.0, 0.0), inside.width() - 70.0, &bidi::line(name), FontId::new(13.0, if loud { theme::bold_family() } else { egui::FontFamily::Proportional }), color);
        let menu = |this: &mut Self, ui: &mut Ui, out: &mut Vec<Command>| {
            ui.set_min_width(200.0);
            for (icon, label, down) in [(Icon::ArrowUp, t("Move up"), false), (Icon::ArrowDown, t("Move down"), true)] { if item(ui, icon, label, p.text).clicked() { out.push(Command::Common(Shared::MoveSection { tag: tag.into(), down })); ui.close(); } }
            if let Some(own) = own {
                if item(ui, Icon::Edit, t("Edit section"), p.text).clicked() { this.dialog = Dialog::Section { tag: Some(own.tag.clone()), name: own.name.clone(), room: None }; ui.close(); }
                if item(ui, Icon::Trash, t("Remove section"), p.alert).on_hover_text(t("Its rooms stay, under Chats.")).clicked() { out.push(Command::Common(Shared::RemoveSection(own.tag.clone()))); ui.close(); }
            }
        };
        if over && movable {
            let spot = Rect::from_center_size(inside.right_center() - vec2(20.0, 0.0), vec2(24.0, 24.0));
            let more = ui.interact(spot, id, Sense::click());
            more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("More options")));
            icon::paint(ui.painter(), icon::within(spot, 18.0), Icon::More, p.text);
            egui::Popup::menu(&more).show(|ui| menu(self, ui, out));
        } else if loud { counter(ui, inside.right_center() - vec2(8.0, 0.0), unread as u64, Color32::TRANSPARENT, p.accent); }
        if response.clicked() {
            let mut settings = state.settings.clone();
            if !settings.closed.remove(tag) { settings.closed.insert(tag.into()); }
            out.push(Command::Configure(settings));
        }
        if movable { response.context_menu(|ui| menu(self, ui, out)); }
    }
}

/// A small sign at the edge of a room's picture: who is around, what is for later, and what everyone can join.
pub(super) fn sign(ui: &Ui, face: Rect, room: &RoomRow, state: &State, back: Color32) {
    let p = palette(ui.ctx());
    let small = |icon, color| {
        let at = face.right_bottom() - vec2(5.0, 5.0);
        ui.painter().circle_filled(at, 8.0, back);
        icon::paint(ui.painter(), Rect::from_center_size(at, vec2(14.0, 14.0)), icon, color);
    };
    if room.low_priority { small(Icon::ArrowDown, p.muted); }
    else if room.video { small(Icon::Video, p.muted); }
    else if let Some(presence) = room.partner.as_ref().and_then(|u| state.presence.get(u)) { dot(ui, face, presence, back); }
    else if room.public { small(Icon::Public, p.link); }
}

pub(super) fn notify_menu(ui: &mut Ui, room: &RoomRow, out: &mut Vec<Command>) {
    ui.set_min_width(240.0);
    for (level, label) in room::levels() { if ticked(ui, room::level(room) == level, label) { out.push(Command::SetNotify { room: room.id.clone(), level }); ui.close(); } }
}

/// An entry of the rail, with an outline around the one that is open. Returns whether the arrow in front of it was pressed, too.
#[expect(clippy::too_many_arguments)]
pub(super) fn place(ui: &mut Ui, label: &str, wide: bool, open: bool, inset: f32, news: (u64, bool), arrow: Option<bool>, draw: impl FnOnce(&mut Ui, Rect)) -> (egui::Response, bool) {
    let p = palette(ui.ctx());
    let (whole, response) = ui.allocate_exact_size(vec2(if wide { ui.available_width() } else { 40.0 }, 40.0), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, open, label));
    let rect = whole.with_min_x(whole.left() + inset);
    let over = response.hovered() || response.has_focus();
    if wide { if open || over { ui.painter().rect_filled(rect, 12, if open { p.raised } else { p.hover }); } }
    else if open { ui.painter().rect_stroke(rect, 12, Stroke::new(3.0, p.text), egui::StrokeKind::Inside); }
    else if over { ui.painter().rect_filled(rect, 12, p.hover); }
    let face = Rect::from_min_size(rect.min, vec2(40.0, 40.0)).shrink(if open && !wide { 5.0 } else { 4.0 });
    draw(ui, face);
    let mut pressed = false;
    if wide {
        let mut end = rect.right() - 10.0;
        if news.0 > 0 { end -= counter(ui, egui::pos2(end, rect.center().y), news.0, Color32::TRANSPARENT, p.accent) + 6.0; } else if news.1 { ui.painter().circle_filled(egui::pos2(end - 5.0, rect.center().y), 4.0, p.accent); end -= 16.0; }
        if let Some(down) = arrow {
            let spot = Rect::from_center_size(egui::pos2(end - 8.0, rect.center().y), vec2(24.0, 24.0));
            let button = ui.interact(spot, response.id.with("arrow"), Sense::click());
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if down { t("Collapse") } else { t("Expand") }));
            icon::paint(ui.painter(), icon::within(spot, 20.0), if down { Icon::Down } else { Icon::Right }, if button.hovered() { p.text } else { p.faint });
            pressed = button.clicked();
            end -= 24.0;
        }
        line(ui, egui::pos2(face.right() + 10.0, rect.center().y), end - face.right() - 12.0, &bidi::line(label), FontId::proportional(15.0), p.text);
        return (response, pressed);
    }
    if news.0 > 0 { counter(ui, egui::pos2(rect.right() + 6.0, rect.top() + 4.0), news.0, p.rail, p.accent); }
    else if news.1 { let at = rect.right_top() + vec2(-3.0, 4.0); ui.painter().circle_filled(at, 7.0, p.rail); ui.painter().circle_filled(at, 4.0, p.accent); }
    (response.on_hover_text(label), pressed)
}

const FAVOURITES: &str = "favourites";
const LATER: &str = "later";

/// The sections of the list from top to bottom, as far as they are wanted.
fn sections(state: &State) -> Vec<&str> {
    let sections = &state.common.sections;
    let own = sections.order.iter().map(String::as_str).filter(|tag| if sections.shown { sections.people || *tag != Sections::PEOPLE } else { *tag == Sections::CHATS });
    [FAVOURITES].into_iter().chain(own).chain([LATER]).collect()
}

/// Where it belongs. Invitations stand first among the chats.
fn section<'a>(state: &'a State, room: &RoomRow, all: &[&'a str]) -> (usize, bool) {
    let invited = room.membership == Membership::Invited;
    let tag = if invited { Sections::CHATS } else if room.favourite { FAVOURITES } else if room.low_priority { LATER }
        else if let Some(tag) = state.tags.get(&room.id).filter(|tag| all.contains(&tag.as_str())) { tag }
        else if room.direct && all.contains(&Sections::PEOPLE) { Sections::PEOPLE } else { Sections::CHATS };
    (all.iter().position(|t| *t == tag).unwrap_or(0), !invited)
}

pub(super) fn visible<'a>(state: &'a State, space: Option<&str>, filter: Filter) -> Vec<&'a RoomRow> {
    use crate::settings::Order;
    let children: Option<std::collections::HashSet<&String>> = space.map(|id| state.space_children.get(id).into_iter().flatten().collect());
    let elsewhere: std::collections::HashSet<&String> = if state.settings.home_all { Default::default() } else { state.space_children.values().flatten().collect() };
    let mut rooms: Vec<_> = state.rooms.iter().filter(|r| {
        let invited = r.membership == Membership::Invited;
        (!r.is_space || invited)
            && children.as_ref().is_none_or(|c| c.contains(&r.id))
            && (space.is_some() || state.settings.home_all || r.direct || r.favourite || !elsewhere.contains(&r.id))
            && !hidden(state, r)
            && match filter {
                Filter::All => true,
                Filter::Unread => r.unread > 0 || r.marked_unread || invited,
                Filter::People => r.direct,
                Filter::Rooms => !r.direct,
                Filter::Favourites => r.favourite,
                Filter::Mentions => r.mentions > 0,
                Filter::Invites => invited,
            }
    }).collect();
    let all = sections(state);
    // Stable, so rooms stay in order of recency inside each group.
    match state.settings.order {
        Order::Activity => rooms.sort_by_key(|r| section(state, r, &all)),
        Order::Alphabet => rooms.sort_by_cached_key(|r| (section(state, r, &all), r.name.to_lowercase())),
        Order::Unread => rooms.sort_by_key(|r| (section(state, r, &all), if !r.in_call.is_empty() { 0 } else if r.mentions > 0 { 1 } else if r.muted { 5 } else if r.unread > 0 { 2 } else if r.marked_unread { 3 } else { 4 })),
    }
    rooms
}

/// An invitation from someone on a list of unwanted people.
pub(super) fn hidden(state: &State, room: &RoomRow) -> bool { room.membership == Membership::Invited && room.inviter.as_ref().is_some_and(|i| state.common.banned.iter().any(|b| b.hides(i))) }

/// A line of the room list.
#[derive(Clone, Copy)]
pub(super) enum Entry<'a> { Heading { tag: &'a str, #[cfg_attr(not(test), expect(dead_code))] rooms: usize, unread: usize }, Room(&'a RoomRow) }

/// Puts a heading above each section, unless there is only one.
pub(super) fn grouped<'a>(state: &'a State, rooms: Vec<&'a RoomRow>) -> Vec<Entry<'a>> {
    let all = sections(state);
    let mut groups: Vec<Vec<&RoomRow>> = vec![Vec::new(); all.len()];
    for room in rooms { groups[section(state, room, &all).0].push(room); }
    let own = |tag: &str| state.common.sections.known.iter().any(|s| s.tag == tag);
    if !state.common.sections.shown || all.iter().zip(&groups).all(|(tag, g)| *tag == Sections::CHATS || (g.is_empty() && !own(tag))) { return groups.into_iter().flatten().map(Entry::Room).collect(); }
    let mut out = Vec::new();
    for (tag, group) in all.into_iter().zip(groups) {
        if group.is_empty() && !own(tag) { continue; }
        out.push(Entry::Heading { tag, rooms: group.len(), unread: group.iter().filter(|r| !r.muted && (r.unread > 0 || r.marked_unread || r.membership == Membership::Invited)).count() });
        if !state.settings.closed.contains(tag) { out.extend(group.into_iter().map(Entry::Room)); }
    }
    out
}
