//! What stands above a conversation, and what is there while none is open.
use super::*;

impl Interface {
    pub(super) fn header(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let joined = room.membership == Membership::Joined;
        // In a small window only the most needed buttons fit next to the name; the room's information leads to the rest.
        let narrow = ui.available_width() < 520.0;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            if joined { self.header_buttons(ui, room, narrow, state, pics, out); }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let face = avatar(ui, &room.id, &room.name, state.face(room), 40.0, pics);
                let partner = room.partner.as_ref();
                let (good, presence) = (partner.is_some_and(|u| state.trusted.contains(u)), partner.and_then(|u| state.presence.get(u)));
                if let Some(presence) = presence { dot(ui, face.rect, presence, p.page); }
                let (rect, name) = ui.allocate_exact_size(vec2(ui.available_width().max(20.0), 48.0), Sense::click());
                name.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, &room.name));
                let signs: Vec<(Icon, Color32, &str)> = [
                    (room.public && !room.direct).then(|| (Icon::Public, p.link, t("Public room"))),
                    good.then(|| (Icon::Verified, p.good, t("Verified person"))),
                ].into_iter().flatten().collect();
                // Whoever isn't around is told about below the name.
                let words = presence.map(|p| if p.said.is_empty() { around(p) } else { format!("{} · {}", around(p), p.said) });
                let high = rect.center().y - if words.is_some() { 9.0 } else { 0.0 };
                let mut left = rect.left() + line(ui, egui::pos2(rect.left(), high), rect.width() - 22.0 * signs.len() as f32, &bidi::line(&room.name), FontId::new(17.0, theme::bold_family()), p.text) + 6.0;
                for (icon, color, label) in signs {
                    let spot = Rect::from_center_size(egui::pos2(left + 8.0, high), vec2(16.0, 16.0));
                    icon::paint(ui.painter(), spot, icon, color);
                    let response = ui.interact(spot, name.id.with(label), Sense::hover());
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, label));
                    response.on_hover_text(label);
                    left += 22.0;
                }
                if let Some(words) = words {
                    let below = Rect::from_min_max(egui::pos2(rect.left(), rect.center().y + 1.0), rect.right_bottom());
                    line(ui, below.left_center() - vec2(0.0, 1.0), rect.width(), &bidi::line(&words), FontId::proportional(13.0), p.muted);
                    ui.interact(below, name.id.with("around"), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &words));
                }
                let name = name.on_hover_cursor(egui::CursorIcon::PointingHand);
                let name = if room.topic.is_empty() { name } else { name.on_hover_text(bidi::line(&room.topic)) };
                if joined && face.clicked() { self.room_settings(room, state, room::Tab::General, out); }
                if joined && name.clicked() { self.beside(Side::Info, room, state, out); }
            });
        });
    }

    fn header_buttons(&mut self, ui: &mut Ui, room: &RoomRow, narrow: bool, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let on = |side: Side| self.side == side && state.thread.is_none();
        let (people, info, threads, chat) = (on(Side::Members), on(Side::Info), on(Side::Threads), on(Side::Chat));
        if !narrow && !room.direct && face_pile(ui, room, state, people, pics).clicked() { self.beside(Side::Members, room, state, out); }
        if icon_toggle(ui, Icon::InfoSolid, t("Room info"), 32.0, info).clicked() { self.beside(Side::Info, room, state, out); }
        if !narrow && icon_toggle(ui, Icon::ThreadsSolid, t("Threads"), 32.0, threads).clicked() { self.beside(Side::Threads, room, state, out); }
        let here = state.call.as_ref().is_some_and(|c| c.room == room.id);
        let shown = (here && !self.stage.small) || self.lobby.as_ref().is_some_and(|l| l.room == room.id) || room.video;
        if shown && icon_toggle(ui, Icon::ChatSolid, t("Chat"), 32.0, chat).clicked() { self.beside(Side::Chat, room, state, out); }
        if room.video { return; }
        if here {
            let small = self.stage.small;
            if icon_button(ui, if small { Icon::PopIn } else { Icon::PopOut }, if small { t("Return to call") } else { t("Minimise call") }, 32.0).clicked() { self.stage.small = !small; if self.side == Side::Chat { self.side = Side::None; } }
        } else if self.lobby.as_ref().is_some_and(|l| l.room == room.id) {
            if icon_button(ui, Icon::Close, t("Close lobby"), 32.0).clicked() { self.lobby = None; if self.side == Side::Chat { self.side = Side::None; } }
        } else if state.call.is_none() {
            if !room.in_call.is_empty() {
                if join(ui, &room.in_call.len().to_string()) { self.enter(room, true); }
                return;
            }
            for (icon, label, video) in [(Icon::Voice, t("Voice call"), false), (Icon::Video, t("Video call"), true)] {
                let button = icon_button(ui, icon, label, 32.0);
                // Two people can also do without a call server.
                if room.members == 2 {
                    egui::Popup::menu(&button).show(|ui| {
                        ui.set_min_width(240.0);
                        if item(ui, icon, t("Group call"), p.text).clicked() { out.push(Command::StartCall { room: room.id.clone(), video }); self.stage.small = false; ui.close(); }
                        if item(ui, icon, t("Direct call"), p.text).on_hover_text(t("Connects the two of you without a call server. Works with older apps.")).clicked() { out.push(Command::StartDirectCall { room: room.id.clone(), video }); self.stage.small = false; ui.close(); }
                    });
                } else if button.clicked() { self.enter(room, video); }
            }
        }
    }

    /// Goes to the door of a call, where the microphone and camera can be set first.
    pub(super) fn enter(&mut self, room: &RoomRow, video: bool) {
        self.lobby = Some(call::Lobby { room: room.id.clone(), mic: true, camera: video });
        self.stage.small = false;
    }

    /// The pinned messages above the conversation, one at a time. Each click leads to one and brings up the one before it.
    pub(super) fn banner(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let pinned: Vec<&Message> = state.pinned.iter().filter_map(|r| match r { Row::Message(m) if m.event_id.as_ref().is_some_and(|id| room.pinned.contains(id)) => Some(&**m), _ => None }).collect();
        let count = pinned.len();
        if self.pin.0 != room.id || self.pin.1 != count { self.pin = (room.id.clone(), count, count.saturating_sub(1)); }
        let Some(m) = pinned.get(self.pin.2) else { return };
        let now = self.pin.2;
        Panel::top("pinned-banner").exact_size(64.0).frame(Frame::new().fill(p.page).inner_margin(Margin { left: 16, right: 16, top: 0, bottom: 0 })).show(ui, |ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if count > 1 {
                let open = self.side == Side::Pinned && state.thread.is_none();
                if text_button(ui, if open { t("Close list") } else { t("View all") }) { self.beside(Side::Pinned, room, state, out); }
                ui.add_space(8.0);
            }
            let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
            let text = format!("{}: {}", m.sender_name, message::gist(&m.body));
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} {text}", t("Pinned message"))));
            if response.has_focus() { ui.painter().rect_filled(rect.shrink2(vec2(0.0, 5.0)), 8, p.hover); }
            let mut left = rect.left();
            if count > 1 {
                // Never more than three marks; with more messages they stand for the group that the current one is in.
                let marks = count.min(3);
                let (first, tall) = (now / marks * marks, 40.0 / marks as f32);
                for i in 0..marks {
                    if first + i >= count { continue; }
                    let top = rect.center().y - 20.0 + tall * i as f32;
                    ui.painter().rect_filled(Rect::from_min_size(egui::pos2(left, top), vec2(2.0, tall - 2.0)), 0, if first + i == now { p.accent } else { p.border });
                }
                left += 10.0;
            }
            icon::paint(ui.painter(), Rect::from_center_size(egui::pos2(left + 10.0, rect.center().y), vec2(20.0, 20.0)), Icon::PinSolid, p.muted);
            left += 28.0;
            let wide = rect.right() - left - 8.0;
            if count > 1 {
                let whole = tf("{} of {} pinned messages", &[&(now + 1).to_string(), &count.to_string()]);
                let numbers = tf("{} of {}", &[&(now + 1).to_string(), &count.to_string()]);
                let high = rect.center().y - 10.0;
                // The numbers stand out, wherever a language puts them.
                if let Some(rest) = whole.strip_prefix(&numbers) {
                    let bold = line(ui, egui::pos2(left, high), wide, &numbers, FontId::new(13.0, theme::bold_family()), p.accent);
                    line(ui, egui::pos2(left + bold, high), wide - bold, rest, FontId::proportional(13.0), p.accent);
                } else { line(ui, egui::pos2(left, high), wide, &whole, FontId::proportional(13.0), p.accent); }
            }
            line(ui, egui::pos2(left, rect.center().y + if count > 1 { 10.0 } else { 0.0 }), wide, &bidi::line(&text), FontId::proportional(15.0), p.text);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && let Some(id) = &m.event_id {
                out.push(Command::OpenAt { room: room.id.clone(), event_id: id.clone() });
                self.pin.2 = now.checked_sub(1).unwrap_or(count - 1);
            }
        }));
    }

    /// Opens something next to the conversation, or closes it if it is there already.
    pub(super) fn beside(&mut self, side: Side, room: &RoomRow, state: &State, out: &mut Vec<Command>) {
        let same = self.side == side && state.thread.is_none();
        if state.thread.is_some() { out.push(Command::CloseThread); }
        self.side = if same { Side::None } else { side };
        self.looking.focus = true;
        match self.side {
            Side::Polls => out.push(Command::Room { room: room.id.clone(), action: crate::backend::rooms::Action::Polls }),
            Side::Threads => out.push(Command::Room { room: room.id.clone(), action: crate::backend::rooms::Action::Threads }),
            _ => {}
        }
    }

    /// What is there while no conversation is open.
    pub(super) fn welcome(&mut self, ui: &mut Ui, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let name = if state.me.name.is_empty() { &state.me.user_id } else { &state.me.name };
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let (tall, wide) = (ui.available_height(), ui.available_width());
            let narrow = wide < 610.0;
            ui.add_space(((tall - if narrow { 330.0 } else { 400.0 }) / 2.0).max(16.0));
            if state.me.avatar.is_none() {
                let face = avatar(ui, &state.me.user_id, name, None, 52.0, pics);
                let spot = Rect::from_center_size(face.rect.right_bottom() - vec2(4.0, 4.0), vec2(26.0, 26.0));
                ui.painter().circle_filled(spot.center(), 13.0, p.page);
                ui.painter().circle_filled(spot.center(), 11.0, p.raised);
                icon::paint(ui.painter(), icon::within(spot, 14.0), Icon::Camera, p.muted);
                if face.on_hover_text(t("Great, that'll help people know it's you")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.show_settings(preferences::Page::open(state), out); }
                ui.add_space(12.0);
                ui.label(RichText::new(tf("Welcome {}", &[&bidi::line(name)])).size(32.0).family(theme::bold_family()));
                ui.label(RichText::new(t("Now, let's help you get started")).size(18.0).family(theme::bold_family()).color(p.muted));
            } else {
                mark(ui, 48.0);
                ui.add_space(12.0);
                ui.label(RichText::new(tf("Welcome to {}", &["Tessera"])).size(32.0).family(theme::bold_family()));
                ui.label(RichText::new(t("Own your conversations.")).size(18.0).family(theme::bold_family()).color(p.muted));
            }
            ui.add_space(if narrow { 24.0 } else { 72.0 });
            let tiles = [(Icon::ChatSolid, t("Send a Direct Message")), (Icon::Explore, t("Explore Public Rooms")), (Icon::Group, t("Create a Group Chat"))];
            let size = if narrow { vec2((wide - 50.0).min(420.0), 48.0) } else { vec2(160.0, 132.0) };
            let (area, _) = ui.allocate_exact_size(if narrow { vec2(size.x, size.y * 3.0 + 10.0) } else { vec2(size.x * 3.0 + 80.0, size.y) }, Sense::hover());
            for (i, (icon, label)) in tiles.into_iter().enumerate() {
                let rect = Rect::from_min_size(area.min + if narrow { vec2(0.0, (size.y + 5.0) * i as f32) } else { vec2((size.x + 40.0) * i as f32, 0.0) }, size);
                let response = ui.interact(rect, ui.scope_id().with(("welcome", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
                let fill = if response.hovered() || response.has_focus() { p.accent.lerp_to_gamma(p.text, 0.12) } else { p.accent };
                ui.painter().rect_filled(rect, 8, fill);
                if narrow {
                    icon::paint(ui.painter(), Rect::from_center_size(rect.left_center() + vec2(28.0, 0.0), vec2(24.0, 24.0)), icon, p.on_accent);
                    line(ui, rect.left_center() + vec2(54.0, 0.0), rect.width() - 64.0, label, FontId::new(15.0, theme::bold_family()), p.on_accent);
                } else {
                    let mut job = egui::text::LayoutJob::simple(label.to_owned(), FontId::new(15.0, theme::bold_family()), p.on_accent, rect.width() - 30.0);
                    job.halign = Align::Center;
                    let text = ui.painter().layout_job(job);
                    let top = rect.center().y - (53.0 + text.size().y) / 2.0;
                    icon::paint(ui.painter(), Rect::from_center_size(egui::pos2(rect.center().x, top + 20.0), vec2(40.0, 40.0)), icon, p.on_accent);
                    ui.painter().galley(egui::pos2(rect.center().x, top + 53.0), text, p.on_accent);
                }
                if response.clicked() { match i {
                    0 => self.dialog = Dialog::Direct(String::new()),
                    1 => { self.dialog = Dialog::Directory { query: String::new(), server: String::new() }; out.push(Command::Browse { query: String::new(), server: String::new() }); }
                    _ => self.dialog = Dialog::NewRoom { name: String::new(), topic: String::new(), encrypted: true, public: false, space: false, video: false },
                } }
            }
        }));
    }
}

/// The pill that leads into a call that others are in already.
fn join(ui: &mut Ui, count: &str) -> bool {
    let p = palette(ui.ctx());
    let text = ui.painter().layout_no_wrap(t("Join").to_owned(), FontId::new(15.0, theme::bold_family()), p.on_accent);
    let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 52.0, 32.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Join")));
    ui.painter().rect_filled(rect, 16, if response.hovered() { p.accent.lerp_to_gamma(p.text, 0.12) } else { p.accent });
    icon::paint(ui.painter(), Rect::from_center_size(rect.left_center() + vec2(22.0, 0.0), vec2(20.0, 20.0)), Icon::Video, p.on_accent);
    ui.painter().galley(egui::pos2(rect.left() + 38.0, rect.center().y - text.size().y / 2.0), text, p.on_accent);
    response.on_hover_text(tf("{} joined", &[count])).clicked()
}

/// The first few people of the room and how many there are.
fn face_pile(ui: &mut Ui, room: &RoomRow, state: &State, on: bool, pics: &mut Pictures) -> egui::Response {
    let p = palette(ui.ctx());
    let faces: Vec<&MemberRow> = state.members.iter().filter(|m| !m.invited).take(3).collect();
    let text = ui.painter().layout_no_wrap(room.members.to_string(), FontId::new(13.0, if on { theme::bold_family() } else { theme::medium_family() }), if on { p.accent } else { p.muted });
    let pile = if faces.is_empty() { 0.0 } else { 20.0 + 14.0 * (faces.len() - 1) as f32 + 8.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(pile + text.size().x + 12.0, 32.0), Sense::click());
    let label = format!("{} {}", t("People"), room.members);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let fill = if on { p.tint } else if response.hovered() || response.has_focus() { p.raised } else { p.page };
    ui.painter().rect_filled(rect, 16, fill);
    // The first one lies on top.
    for (i, m) in faces.iter().enumerate().rev() {
        let at = egui::pos2(rect.left() + 16.0 + 14.0 * i as f32, rect.center().y);
        ui.painter().circle_filled(at, 11.0, fill);
        paint_avatar(ui, Rect::from_center_size(at, vec2(20.0, 20.0)), &m.user_id, &m.name, m.avatar.as_deref(), pics);
    }
    ui.painter().galley(egui::pos2(rect.right() - 6.0 - text.size().x, rect.center().y - text.size().y / 2.0), text, p.muted);
    response.on_hover_text(label)
}
