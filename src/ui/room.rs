//! Settings of a room or space.
use super::*;
use crate::backend::rooms::{Action, LEVELS};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tab { #[default] General, Access, Permissions, Moderation, Notifications, Widgets, Advanced }

#[derive(Default)]
pub(super) struct Page { pub tab: Tab, room: String, name: String, topic: String, alias: String, server: String, version: String, widget: (String, String), sure: bool }

/// How much a room may notify. Without a choice of its own it does what the account's settings say.
pub(super) fn levels() -> [(Option<Notify>, &'static str); 4] { [(None, t("Match default setting")), (Some(Notify::All), t("All messages")), (Some(Notify::Mentions), t("Mentions and keywords")), (Some(Notify::Nothing), t("Mute room"))] }

/// The level a room has now.
pub(super) fn level(room: &RoomRow) -> Option<Notify> { room.notify.or(room.muted.then_some(Notify::Nothing)) }

impl Interface {
    pub(super) fn room_settings(&mut self, room: &RoomRow, _: &State, tab: Tab, out: &mut Vec<Command>) {
        self.room = Page { tab, room: room.id.clone(), name: room.name.clone(), topic: room.topic.clone(), ..Page::default() };
        self.dialog = Dialog::Room;
        out.push(Command::Room { room: room.id.clone(), action: Action::Load });
    }

    pub(super) fn room_page(&mut self, ui: &mut Ui, state: &State, pics: &mut Pictures, done: &mut bool, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let Self { room: page, dialog, .. } = self;
        let Some(room) = state.rooms.iter().find(|r| r.id == page.room) else { *done = true; return };
        let details = Some(&state.details).filter(|d| d.room == room.id);
        let act = |action: Action| Command::Room { room: room.id.clone(), action };
        let allowed = |name: &str| details.is_some_and(|d| d.mine >= d.levels.get(name).copied().unwrap_or(50));
        ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if side::shut(ui, Icon::Close, t("Close")) { *done = true; }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(format!("{} - {}", if room.is_space { t("Space settings") } else { t("Room Settings") }, bidi::line(&room.name))).size(24.0).family(theme::bold_family())).truncate()));
        }));
        ui.add_space(8.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(200.0, 0.0), Layout::top_down_justified(Align::Min), |ui| {
                ui.set_width(200.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                for (choice, icon, name) in [(Tab::General, Icon::Settings, t("General")), (Tab::Access, Icon::Lock, t("Security & Privacy")), (Tab::Permissions, Icon::People, t("Roles & Permissions")), (Tab::Moderation, Icon::Shield, t("Moderation")), (Tab::Notifications, Icon::Bell, t("Notifications")), (Tab::Widgets, Icon::Extensions, t("Extensions")), (Tab::Advanced, Icon::More, t("Advanced"))] {
                    if tab(ui, icon, name, page.tab == choice) { page.tab = choice; page.sure = false; }
                }
            });
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.set_height((ui.ctx().content_rect().height() - 200.0).clamp(240.0, 560.0));
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.set_width(ui.available_width() - 12.0);
                    if details.is_none() && !matches!(page.tab, Tab::General | Tab::Notifications) { spinner(ui); return; }
                    let d = details.cloned().unwrap_or_default();
                    match page.tab {
                        Tab::General => {
                            ui.horizontal(|ui| {
                                avatar(ui, &room.id, &room.name, state.face(room), 56.0, pics);
                                if ui.add_enabled(allowed("m.room.avatar"), egui::Button::new(t("Change picture"))).clicked() { let room = room.id.clone(); picker::ask(ui.ctx(), picker::Kind::Picture, move |mut paths| Some(picker::Choice::Do(Command::Room { room, action: Action::SetPicture(Some(paths.pop()?)) }))); }
                                if room.avatar.is_some() && ui.add_enabled(allowed("m.room.avatar"), egui::Button::new(t("Remove picture"))).clicked() { out.push(act(Action::SetPicture(None))); }
                            });
                            entry(ui, t("Name"), &mut page.name);
                            entry(ui, t("Topic"), &mut page.topic);
                            if ui.add_enabled((&page.name, &page.topic) != (&room.name, &room.topic) && !page.name.trim().is_empty(), egui::Button::new(t("Save"))).clicked() {
                                if page.name != room.name { out.push(Command::SetRoomName { room: room.id.clone(), name: page.name.trim().into() }); }
                                if page.topic != room.topic { out.push(Command::SetRoomTopic { room: room.id.clone(), topic: page.topic.trim().into() }); }
                            }
                            ui.separator();
                            if room.is_space { return; }
                            if ui.button(if room.direct { t("Treat as a room") } else { t("Treat as a direct chat") }).clicked() { out.push(act(Action::SetDirect(!room.direct))); }
                            let spaces: Vec<_> = state.rooms.iter().filter(|r| r.is_space && r.membership == Membership::Joined).collect();
                            if !spaces.is_empty() { ui.label(RichText::new(t("Spaces")).small().color(p.muted)); }
                            for space in spaces {
                                let mut on = state.space_children.get(&space.id).is_some_and(|c| c.contains(&room.id));
                                if switch(ui, &mut on, &space.name, "").changed() { out.push(act(Action::PutInSpace { space: space.id.clone(), on })); }
                            }
                            ui.separator();
                            if ui.button(RichText::new(t("Leave room")).color(p.alert)).clicked() { *dialog = Dialog::Leave(room.id.clone()); *done = true; }
                        }
                        Tab::Access => {
                            headline(ui, t("Who can join"));
                            let may = allowed("m.room.join_rules");
                            for (rule, name) in [("invite", t("Only people who are invited")), ("knock", t("Anyone can ask to join")), ("restricted", t("Members of its spaces")), ("public", t("Anyone"))] {
                                if ui.add_enabled(may && (rule != "restricted" || !d.parents.is_empty()), egui::RadioButton::new(d.join == rule, name)).clicked() { out.push(act(Action::SetJoin(rule.into()))); }
                            }
                            if room.encrypted && d.join == "public" { ui.label(RichText::new(t("Anyone can join and read, so encryption protects little here.")).small().color(p.muted)); }
                            ui.add_space(8.0);
                            headline(ui, t("Who can read earlier messages"));
                            for (rule, name) in [("shared", t("Members, from the beginning")), ("invited", t("Members, since they were invited")), ("joined", t("Members, since they joined")), ("world_readable", t("Anyone, without joining"))] {
                                if ui.add_enabled(allowed("m.room.history_visibility"), egui::RadioButton::new(d.history == rule, name)).clicked() { out.push(act(Action::SetHistory(rule.into()))); }
                            }
                            ui.add_space(8.0);
                            let mut guests = d.guests;
                            if ui.add_enabled_ui(allowed("m.room.guest_access"), |ui| switch(ui, &mut guests, t("Guests can join"), "")).inner.changed() { out.push(act(Action::SetGuests(guests))); }
                            let mut published = d.published;
                            if ui.add_enabled_ui(allowed("m.room.canonical_alias"), |ui| switch(ui, &mut published, t("List in the public directory"), "")).inner.changed() { out.push(act(Action::Publish(published))); }
                            ui.add_space(8.0);
                            headline(ui, t("Addresses"));
                            for alias in &d.aliases { ui.horizontal(|ui| {
                                if ui.radio(d.main_alias.as_ref() == Some(alias), alias).on_hover_text(t("Main address")).clicked() { out.push(act(Action::MainAlias(Some(alias.clone())))); }
                                if ui.small_button(t("Remove")).clicked() { out.push(act(Action::RemoveAlias(alias.clone()))); }
                            }); }
                            ui.horizontal(|ui| {
                                ui.add(TextEdit::singleline(&mut page.alias).hint_text("#name:server").desired_width(260.0));
                                if ui.add_enabled(page.alias.len() > 1, egui::Button::new(t("Add"))).clicked() { out.push(act(Action::AddAlias(std::mem::take(&mut page.alias).trim().into()))); }
                            });
                            ui.add_space(8.0);
                            if room.encrypted { ui.colored_label(p.good, t("Messages are end-to-end encrypted.")); }
                            else if !room.is_space {
                                switch(ui, &mut page.sure, t("I understand that encryption can't be turned off again"), "");
                                if ui.add_enabled(page.sure && allowed("m.room.encryption"), egui::Button::new(t("Turn on encryption"))).clicked() { out.push(act(Action::Encrypt)); }
                            }
                        }
                        Tab::Permissions => {
                            let may = allowed("m.room.power_levels");
                            ui.label(RichText::new(t("The role someone needs for each action.")).color(p.muted));
                            egui::Grid::new("levels").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| for (name, label) in LEVELS {
                                let now = d.levels.get(name).copied().unwrap_or(0);
                                ui.label(t(label));
                                let title = |v: i64| match v { 100 => t("Admin").to_owned(), 50 => t("Moderator").to_owned(), 0 => t("Member").to_owned(), other => other.to_string() };
                                ui.add_enabled_ui(may && now <= d.mine, |ui| egui::ComboBox::from_id_salt(name).selected_text(title(now)).show_ui(ui, |ui| for value in [0, 50, 100] {
                                    if value <= d.mine && ui.selectable_label(now == value, title(value)).clicked() { out.push(act(Action::Level { name: name.into(), value })); }
                                }));
                                ui.end_row();
                            });
                            ui.add_space(8.0);
                            if ui.add_enabled(may, egui::Button::new(t("Let everyone join calls"))).clicked() { out.push(Command::AllowCalls(room.id.clone())); }
                        }
                        Tab::Moderation => {
                            headline(ui, t("Waiting to be let in"));
                            if d.knocking.is_empty() { ui.label(RichText::new(t("Nobody")).color(p.muted)); }
                            for m in &d.knocking { ui.horizontal(|ui| {
                                ui.label(&m.name).on_hover_text(&m.user_id);
                                if ui.button(t("Let in")).clicked() { out.push(act(Action::LetIn(m.user_id.clone()))); }
                                if ui.button(t("Turn away")).clicked() { out.push(Command::Kick { room: room.id.clone(), user: m.user_id.clone(), reason: String::new() }); }
                            }); }
                            headline(ui, t("Banned"));
                            if d.banned.is_empty() { ui.label(RichText::new(t("Nobody")).color(p.muted)); }
                            for m in &d.banned { ui.horizontal(|ui| {
                                ui.label(&m.name).on_hover_text(&m.user_id);
                                if ui.add_enabled(allowed("ban"), egui::Button::new(t("Lift ban"))).clicked() { out.push(act(Action::Unban(m.user_id.clone()))); }
                            }); }
                            headline(ui, t("Blocked servers"));
                            for name in &d.blocked_servers { ui.horizontal(|ui| { ui.label(name); if ui.small_button(t("Unblock")).clicked() { out.push(act(Action::BlockServer { name: name.clone(), on: false })); } }); }
                            ui.horizontal(|ui| {
                                ui.add(TextEdit::singleline(&mut page.server).hint_text("example.org").desired_width(260.0));
                                if ui.add_enabled(!page.server.trim().is_empty() && allowed("m.room.server_acl"), egui::Button::new(t("Block"))).clicked() { out.push(act(Action::BlockServer { name: std::mem::take(&mut page.server).trim().into(), on: true })); }
                            });
                        }
                        Tab::Notifications => {
                            headline(ui, t("Notify me about"));
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for (choice, label, more) in [(None, t("Match default setting"), t("Get notifications as set up in your settings")), (Some(Notify::All), t("All messages"), t("Get notified for every message")), (Some(Notify::Mentions), t("Mentions and keywords"), t("Get notified only with mentions and keywords as set up in your settings")), (Some(Notify::Nothing), t("Mute room"), t("You won't get any notifications"))] {
                                if ui.radio(level(room) == choice, label).clicked() { out.push(Command::SetNotify { room: room.id.clone(), level: choice }); }
                                Frame::new().inner_margin(Margin { left: 22, right: 0, top: 0, bottom: 10 }).show(ui, |ui| ui.add(egui::Label::new(RichText::new(more).size(13.0).color(p.muted)).wrap()));
                            }
                        }
                        Tab::Widgets => {
                            ui.label(RichText::new(t("Widgets are web pages that the room shares. They open in a window of their own.")).color(p.muted));
                            for w in &d.widgets { ui.horizontal(|ui| {
                                ui.label(&w.name).on_hover_text(&w.url);
                                if ui.button(t("Open")).clicked() { out.push(Command::OpenWidget { room: room.id.clone(), widget: w.clone() }); *done = true; }
                                if ui.add_enabled(allowed("im.vector.modular.widgets"), egui::Button::new(t("Remove"))).clicked() { out.push(act(Action::RemoveWidget(w.id.clone()))); }
                            }); }
                            ui.separator();
                            entry(ui, t("Name"), &mut page.widget.0);
                            entry(ui, t("Web address"), &mut page.widget.1);
                            if ui.add_enabled(page.widget.1.starts_with("https://") && allowed("im.vector.modular.widgets"), egui::Button::new(t("Add widget"))).clicked() {
                                let (name, url) = std::mem::take(&mut page.widget);
                                out.push(act(Action::AddWidget { name: if name.trim().is_empty() { t("Custom widget").into() } else { name.trim().into() }, url: url.trim().into() }));
                            }
                        }
                        Tab::Advanced => {
                            if let Some(ms) = d.keep_ms { ui.label(tf("Messages are kept for {} days.", &[&(ms / 86_400_000).max(1).to_string()])); }
                            if !d.bridges.is_empty() { headline(ui, t("Connected networks")); }
                            for [network, channel, bot] in &d.bridges { ui.label(format!("{network}: {channel}")).on_hover_text(tf("Connected by {}", &[bot])); }
                            if !d.bridges.is_empty() { ui.separator(); }
                            for (label, value) in [(t("Room ID"), &room.id), (t("Room version"), &d.version)] { ui.horizontal(|ui| { ui.label(RichText::new(label).color(p.muted)); ui.add(egui::Label::new(value).selectable(true)); }); }
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(t("Move to a newer version"));
                                ui.add(TextEdit::singleline(&mut page.version).hint_text("12").desired_width(50.0));
                                if ui.add_enabled(!page.version.trim().is_empty() && allowed("m.room.tombstone"), egui::Button::new(t("Upgrade"))).clicked() { out.push(act(Action::Upgrade(page.version.trim().into()))); }
                            });
                            ui.label(RichText::new(t("Upgrading makes a new room and closes this one.")).small().color(p.muted));
                            if room.encrypted && ui.button(t("Use new encryption keys from now on")).clicked() { out.push(act(Action::NewKeys)); }
                            if ui.button(t("Developer tools")).clicked() { *dialog = Dialog::tools(); *done = true; }
                        }
                    }
                });
            });
        });
    }
}
