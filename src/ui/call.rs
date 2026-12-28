//! Calls: who is in them, and the controls.
use super::*;
use crate::call::engine::Shown;

const REACTIONS: [&str; 19] = ["👍", "🎉", "👏", "❤️", "😂", "🐶", "🐱", "💡", "🦗", "👎", "😵‍💫", "👌", "🥰", "😄", "🦌", "🤘", "👋", "🥁", "🛎️"];

/// How the call is arranged. Kept while the call lasts.
#[derive(Default)]
pub(super) struct Stage { /** Muted again when the space bar is let go. */ talking: bool, pub full: bool, pub spotlight: bool, chosen: Option<(String, String, bool)>, /** How wide each tile is right now, in pixels. */ pub now: Shown, /** What the call was told last. */ pub told: Option<Shown> }

type Tile<'a> = (&'a Caller, bool);

impl Interface {
    /// A small window that keeps a call in reach while reading elsewhere. It can be dragged around.
    pub(super) fn floating_call(&mut self, ui: &mut Ui, call: &Call, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = theme::DARK;
        let area = ui.ctx().content_rect();
        let frame = Frame::new().fill(p.page).stroke(Stroke::new(1.0, p.line)).corner_radius(14).inner_margin(Margin::same(8)).shadow(ui.visuals().popup_shadow);
        egui::Window::new("floating-call").title_bar(false).resizable(true).collapsible(false).frame(frame).default_pos(area.right_bottom() - vec2(340.0, 330.0)).default_size(vec2(300.0, 220.0)).min_size(vec2(230.0, 160.0)).max_size(vec2(640.0, 480.0)).constrain(true).show(ui.ctx(), |ui| {
            let name = state.rooms.iter().find(|r| r.id == call.room).map_or("", |r| &r.name);
            Panel::bottom("floating-controls").show_separator_line(false).frame(Frame::new()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let size = 34.0;
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add_space(((ui.available_width() - 4.0 * size - 24.0) / 2.0).max(0.0));
                    if round(ui, if call.mic { Icon::Mic } else { Icon::MicOff }, if call.mic { t("Mute") } else { t("Unmute") }, size, !call.mic).clicked() { out.push(Command::MuteMicrophone(call.mic)); }
                    if round(ui, if call.camera { Icon::Video } else { Icon::VideoOff }, if call.camera { t("Stop camera") } else { t("Start camera") }, size, !call.camera).clicked() { out.push(Command::Camera(!call.camera)); }
                    if round(ui, Icon::Expand, t("Open"), size, false).clicked() { self.open(call.room.clone(), out); }
                    if hang_up(ui, size).clicked() { out.push(Command::LeaveCall); }
                });
            });
            ui.vertical_centered(|ui| ui.add(egui::Label::new(RichText::new(tf("In a call: {}", &[name])).small().color(p.muted)).truncate()));
            let rect = ui.available_rect_before_wrap();
            let me = |c: &Caller| c.user_id == state.me.user_id && c.device_id == state.me.device_id;
            // Whoever shares a screen, or else whoever speaks.
            let shown = call.people.iter().find(|c| c.screen.is_some()).map(|c| (c, true)).or_else(|| call.people.iter().find(|c| c.speaking && !me(c)).or_else(|| call.people.iter().find(|c| !me(c) && c.video.is_some())).or_else(|| call.people.iter().find(|c| !me(c))).or_else(|| call.people.first()).map(|c| (c, false)));
            if let Some((caller, screen)) = shown {
                tile(ui, rect, caller, screen, state, pics);
                self.stage.now.insert((caller.user_id.clone(), caller.device_id.clone(), screen), width(ui, rect));
            }
            ui.allocate_rect(rect, Sense::hover());
        });
    }
}

/// How many pixels wide someone is drawn. In steps, so that dragging an edge doesn't ask for a new size all the time.
fn width(ui: &Ui, rect: Rect) -> u32 { (rect.width().min(rect.height() * 16.0 / 9.0) * ui.ctx().pixels_per_point() / 160.0).ceil().max(1.0) as u32 * 160 }

fn hang_up(ui: &mut Ui, size: f32) -> egui::Response {
    let (rect, leave) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    leave.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Leave call")));
    ui.painter().circle_filled(rect.center(), size / 2.0, if leave.hovered() || leave.has_focus() { theme::DARK.alert } else { theme::LIGHT.alert });
    icon::paint(ui.painter(), icon::within(rect, size * 0.55), Icon::HangUp, Color32::WHITE);
    leave.on_hover_text(t("Leave call"))
}

/// What may be shown behind the user.
pub(super) fn backgrounds(ui: &mut Ui, settings: &mut crate::settings::Settings) {
    ui.radio_value(&mut settings.calls.background, String::new(), t("Nothing"));
    ui.radio_value(&mut settings.calls.background, "blur".into(), t("Blurred"));
    let own = !matches!(settings.calls.background.as_str(), "" | "blur");
    let name = std::path::Path::new(&settings.calls.background).file_name().filter(|_| own).map(|n| n.to_string_lossy().into_owned());
    if ui.radio(own, name.map_or_else(|| t("A picture…").to_owned(), |n| tf("Picture: {}", &[&n]))).clicked() {
        let settings = settings.clone();
        picker::ask(ui.ctx(), picker::Kind::Picture, move |mut paths| { let mut settings = settings; settings.calls.background = paths.pop()?.to_str()?.to_owned(); Some(picker::Choice::Do(Command::Configure(settings))) });
    }
}

impl Stage {
    /// Pictures are only asked for in the size they are drawn, and not at all while the call is out of sight.
    pub fn tell(&mut self, running: bool, out: &mut Vec<Command>) {
        if !running { self.told = None; return; }
        if self.told.as_ref() != Some(&self.now) { self.told = Some(self.now.clone()); out.push(Command::CallView(self.now.clone())); }
    }

    /// The same keys as in Element Call, while nothing is being written.
    fn keys(&mut self, ui: &Ui, call: &Call, raised: bool, out: &mut Vec<Command>) {
        // Letting go always counts, or the microphone would stay on.
        if self.talking && !ui.input(|i| i.key_down(Key::Space)) { self.talking = false; out.push(Command::MuteMicrophone(true)); }
        if ui.memory(|m| m.focused().is_some() || m.top_modal_layer().is_some()) || egui::Popup::is_any_open(ui.ctx()) { return; }
        let pressed = |key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
        if pressed(Key::M) { out.push(Command::MuteMicrophone(call.mic)); }
        if pressed(Key::V) { out.push(Command::Camera(!call.camera)); }
        if pressed(Key::Space) && !call.mic && !self.talking { self.talking = true; out.push(Command::MuteMicrophone(false)); }
        if call.direct { return; }
        if pressed(Key::H) { out.push(Command::RaiseHand(!raised)); }
        for (key, emoji) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5].into_iter().zip(REACTIONS) { if pressed(key) { out.push(Command::CallReaction(emoji.into())); } }
    }

    pub fn show(&mut self, ui: &mut Ui, call: &Call, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        // Calls are dark in both looks, so that faces stand out.
        let p = theme::DARK;
        let raised = call.people.iter().any(|c| c.hand && c.user_id == state.me.user_id && c.device_id == state.me.device_id);
        self.keys(ui, call, raised, out);
        Panel::bottom("call-controls").show_separator_line(false).frame(Frame::new().inner_margin(Margin { left: 0, right: 0, top: 10, bottom: 0 })).show(ui, |ui| {
            let ringing = call.direct && call.people.len() < 2;
            let (icon, said) = if call.held { (Icon::Pause, t("You put the call on hold")) } else if call.waiting { (Icon::Pause, t("They put you on hold")) } else if call.deaf { (Icon::BellOff, t("You don't hear anyone")) } else if ringing { (Icon::Bell, t("Ringing…")) } else if !call.connected { (Icon::More, t("Connecting…")) } else if call.encrypted { (Icon::Lock, t("End-to-end encrypted")) } else { (Icon::LockOff, t("Not end-to-end encrypted")) };
            let count = if call.direct { 8.0 } else { 9.0 };
            let wide = ui.available_width();
            let size = ((wide - 24.0) / count - 10.0).clamp(30.0, 48.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.add_space(((wide - count * (size + 10.0)) / 2.0).max(0.0));
                if round(ui, if call.mic { Icon::Mic } else { Icon::MicOff }, if call.mic { t("Mute") } else { t("Unmute") }, size, !call.mic).clicked() { out.push(Command::MuteMicrophone(call.mic)); }
                if round(ui, if call.camera { Icon::Video } else { Icon::VideoOff }, if call.camera { t("Stop camera") } else { t("Start camera") }, size, !call.camera).clicked() { out.push(Command::Camera(!call.camera)); }
                let share = round(ui, Icon::Screen, if call.sharing { t("Stop sharing") } else { t("Share screen") }, size, call.sharing);
                // Where the desktop has no chooser of its own, there is a list.
                if call.sharing || call.screens.is_empty() { if share.clicked() { out.push(Command::ShareScreen(!call.sharing)); } }
                else { egui::Popup::menu(&share).show(|ui| ScrollArea::vertical().max_height(320.0).show(ui, |ui| for (id, name) in &call.screens {
                    if ui.add(egui::Button::new(name).truncate()).clicked() { out.push(Command::ShareFrom(id.clone())); ui.close(); }
                })); }
                if !call.direct {
                    if round(ui, Icon::Hand, if raised { t("Lower hand") } else { t("Raise hand") }, size, raised).clicked() { out.push(Command::RaiseHand(!raised)); }
                    let react = round(ui, Icon::React, t("React"), size, false);
                    egui::Popup::menu(&react).show(|ui| ui.horizontal_wrapped(|ui| for emoji in REACTIONS { if ui.button(RichText::new(emoji).size(20.0).family(theme::face_family(emoji))).clicked() { out.push(Command::CallReaction(emoji.into())); ui.close(); } }));
                } else if ui.add_enabled_ui(call.connected, |ui| round(ui, if call.held { Icon::Play } else { Icon::Pause }, if call.held { t("Go on with the call") } else { t("Put on hold") }, size, call.held)).inner.clicked() { out.push(Command::HoldCall(!call.held)); }
                let devices = round(ui, Icon::Settings, t("Devices"), size, false);
                egui::Popup::menu(&devices).show(|ui| {
                    let mut settings = state.settings.clone();
                    for (label, list, value) in [(t("Microphone"), &call.microphones, &mut settings.microphone), (t("Speaker"), &call.speakers, &mut settings.speaker), (t("Camera"), &call.cameras, &mut settings.camera)] {
                        ui.label(RichText::new(label).small().color(palette(ui.ctx()).muted));
                        ui.radio_value(value, String::new(), t("Like the system"));
                        for (id, name) in list { ui.radio_value(value, id.clone(), name); }
                    }
                    ui.label(RichText::new(t("Behind me")).small().color(palette(ui.ctx()).muted));
                    backgrounds(ui, &mut settings);
                    ui.separator();
                    let mut deaf = call.deaf;
                    if ui.checkbox(&mut deaf, t("Don't let me hear anyone")).changed() { out.push(Command::Deafen(deaf)); }
                    if settings != state.settings { out.push(Command::Configure(settings)); }
                });
                if round(ui, if self.spotlight { Icon::Grid } else { Icon::Spotlight }, if self.spotlight { t("Show everyone") } else { t("Focus on one") }, size, false).clicked() { self.spotlight = !self.spotlight; self.chosen = None; }
                if round(ui, if self.full { Icon::Collapse } else { Icon::Expand }, if self.full { t("Show the conversation") } else { t("Fill the window") }, size, false).clicked() { self.full = !self.full; }
                if hang_up(ui, size).clicked() { self.full = false; out.push(Command::LeaveCall); }
            });
            ui.horizontal(|ui| {
                let said = ui.painter().layout_no_wrap(said.to_owned(), FontId::proportional(12.0), p.muted);
                ui.add_space(((wide - said.size().x - 20.0) / 2.0).max(0.0));
                let (rect, response) = ui.allocate_exact_size(vec2(said.size().x + 20.0, 16.0), Sense::hover());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, said.text()));
                icon::paint(ui.painter(), Rect::from_min_size(rect.min + vec2(0.0, 1.0), vec2(14.0, 14.0)), icon, p.muted);
                ui.painter().galley(rect.min + vec2(20.0, 0.0), said.clone(), p.muted);
            });
        });
        // A shared screen is a tile of its own, ahead of the cameras.
        let mut tiles: Vec<Tile> = call.people.iter().filter(|c| c.screen.is_some()).map(|c| (c, true)).collect();
        // Those with a hand up come first, so they aren't overlooked.
        let mut people: Vec<&Caller> = call.people.iter().collect();
        people.sort_by_key(|c| !c.hand);
        tiles.extend(people.into_iter().map(|c| (c, false)));
        let area = ui.available_rect_before_wrap();
        let key = |t: &Tile| (t.0.user_id.clone(), t.0.device_id.clone(), t.1);
        let places = if self.spotlight && tiles.len() > 1 {
            let main = self.chosen.as_ref().and_then(|c| tiles.iter().position(|t| key(t) == *c))
                .or_else(|| tiles.iter().position(|t| t.1)).or_else(|| tiles.iter().position(|t| t.0.speaking && t.0.user_id != state.me.user_id)).unwrap_or(0);
            let first = tiles.remove(main);
            tiles.insert(0, first);
            spotlight(area, tiles.len())
        } else { grid(area, tiles.len()) };
        for ((caller, screen), rect) in tiles.iter().zip(places) {
            tile(ui, rect, caller, *screen, state, pics);
            self.now.insert(key(&(caller, *screen)), width(ui, rect));
            let response = ui.interact(rect, ui.scope_id().with(("tile", key(&(caller, *screen)))), Sense::click());
            if response.double_clicked() { self.full = !self.full; } else if response.clicked() && tiles.len() > 1 { self.spotlight = true; self.chosen = Some(key(&(caller, *screen))); }
            let other = (&caller.user_id, &caller.device_id) != (&state.me.user_id, &state.me.device_id);
            if other { response.context_menu(|ui| {
                let mut percent = if caller.loudness == 0 { 100 } else { caller.loudness };
                ui.label(RichText::new(t("Loudness")).small().color(palette(ui.ctx()).muted));
                if ui.add(egui::Slider::new(&mut percent, 5..=200).suffix("%")).changed() { out.push(Command::Loudness { user: caller.user_id.clone(), device: caller.device_id.clone(), percent }); }
                if !call.direct && ui.button(if caller.silenced { t("Hear them again") } else { t("Mute for me") }).clicked() { out.push(Command::Silence { user: caller.user_id.clone(), device: caller.device_id.clone(), on: !caller.silenced }); ui.close(); }
                if (caller.screen.is_some() || caller.hidden) && ui.button(if caller.hidden { t("Watch their screen") } else { t("Stop watching this screen") }).clicked() { out.push(Command::HideScreen { user: caller.user_id.clone(), device: caller.device_id.clone(), on: !caller.hidden }); ui.close(); }
            }); }
            if other && (*screen || caller.hidden) {
                let (icon, label) = if *screen { (Icon::Close, t("Stop watching this screen")) } else { (Icon::Screen, t("Watch their screen")) };
                let size = if rect.height() < 130.0 { 26.0 } else { 34.0 };
                let place = Rect::from_min_size(rect.right_top() + vec2(-size - 8.0, 8.0), vec2(size, size));
                let clicked = ui.scope_builder(egui::UiBuilder::new().id_salt(("watch", key(&(caller, *screen)))).max_rect(place), |ui| round(ui, icon, label, size, false)).inner.clicked();
                if clicked { out.push(Command::HideScreen { user: caller.user_id.clone(), device: caller.device_id.clone(), on: *screen }); }
            }
            if caller.open { response.on_hover_text(t("Something they send isn't encrypted, although this call is. It isn't played, as somebody else could have put it there.")); }
        }
    }
}

/// One of the round buttons below a call. It is light where something is switched away from the usual.
fn round(ui: &mut Ui, icon: Icon, label: &str, size: f32, on: bool) -> egui::Response {
    let p = theme::DARK;
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let over = response.hovered() || response.has_focus();
    let (fill, color) = if on { (p.text, p.page) } else { (if over { p.line } else { p.page }, p.text) };
    ui.painter().circle(rect.center(), size / 2.0 - 0.5, fill, Stroke::new(1.0, if on { p.text } else if over { p.muted } else { p.border }));
    icon::paint(ui.painter(), icon::within(rect, size * 0.5), icon, color);
    response.on_hover_text(label)
}

fn tile(ui: &Ui, rect: Rect, caller: &Caller, screen: bool, state: &State, pics: &mut Pictures) {
    let p = theme::DARK;
    ui.painter().rect_filled(rect, 14, p.raised);
    let small = rect.height() < 130.0;
    let member = state.members.iter().find(|m| m.user_id == caller.user_id);
    let name = member.map_or(caller.user_id.as_str(), |m| &m.name);
    match if screen { &caller.screen } else { &caller.video } {
        Some(frame) => {
            let texture = pics.upload(ui.ctx(), &format!("call:{}:{}:{screen}", caller.user_id, caller.device_id), frame);
            let fit = (rect.width() / frame.width as f32).min(rect.height() / frame.height as f32);
            let mine = caller.user_id == state.me.user_id && caller.device_id == state.me.device_id;
            let side = if mine && !screen && state.settings.calls.mirror { Rect::from_min_max(egui::pos2(1.0, 0.0), egui::pos2(0.0, 1.0)) } else { Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)) };
            egui::Image::new(&texture).uv(side).corner_radius(14).paint_at(ui, Rect::from_center_size(rect.center(), vec2(frame.width as f32, frame.height as f32) * fit));
        }
        // In a small tile the name needs the lower part.
        None => paint_avatar(ui, Rect::from_center_size(rect.center() - vec2(0.0, if small { 13.0 } else { 0.0 }), egui::Vec2::splat((rect.height() * 0.45).clamp(20.0, 96.0))), &caller.user_id, name, member.and_then(|m| m.avatar.as_deref()), pics),
    }
    if caller.speaking && !screen { ui.painter().rect_stroke(rect, 14, Stroke::new(3.0, p.accent), egui::StrokeKind::Inside); }
    let note = if caller.open { t(", not encrypted") } else if caller.silenced { t(", muted for you") } else if !caller.connected { t(", connecting") } else if caller.locked { t(", waiting for key") } else if caller.muted { t(", muted") } else { "" };
    let mut job = egui::text::LayoutJob::simple_singleline(if screen { tf("{}'s screen", &[name]) } else { format!("{name}{note}") }, FontId::proportional(12.5), Color32::WHITE);
    job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 56.0).max(10.0));
    let galley = ui.painter().layout_job(job);
    let label = Rect::from_min_size(rect.left_bottom() + if small { vec2(5.0, -29.0) } else { vec2(10.0, -38.0) }, vec2(galley.size().x + 36.0, if small { 24.0 } else { 28.0 }));
    ui.painter().rect_filled(label, 14, if caller.open { theme::LIGHT.alert } else { p.page });
    let quiet = caller.muted || caller.silenced;
    icon::paint(ui.painter(), Rect::from_center_size(label.left_center() + vec2(16.0, 0.0), vec2(16.0, 16.0)), if screen { Icon::Screen } else if quiet { Icon::MicOff } else { Icon::Mic }, if quiet && !caller.open { p.alert } else { Color32::WHITE });
    ui.painter().galley(egui::pos2(label.left() + 28.0, label.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
    if state.settings.developer && let Some(frame) = if screen { &caller.screen } else { &caller.video } { ui.painter().text(rect.right_bottom() - vec2(10.0, 10.0), Align2::RIGHT_BOTTOM, format!("{}×{}", frame.width, frame.height), FontId::monospace(11.0), Color32::WHITE); }
    if screen { return; }
    let badge = |at: egui::Pos2, text: &str| { ui.painter().circle_filled(at, if small { 12.0 } else { 17.0 }, Color32::from_black_alpha(170)); ui.painter().text(at, Align2::CENTER_CENTER, text, FontId::proportional(if small { 14.0 } else { 20.0 }), Color32::WHITE); };
    let edge = if small { 17.0 } else { 24.0 };
    if caller.hand { 
        badge(rect.left_top() + vec2(edge, edge), "✋");
        if state.settings.calls.hand_timer && caller.hand_since > 0 {
            let up = now_ms().saturating_sub(caller.hand_since) / 1000;
            ui.painter().text(rect.left_top() + vec2(edge * 2.0, edge), Align2::LEFT_CENTER, format!("{}:{:02}", up / 60, up % 60), FontId::proportional(13.0), Color32::WHITE);
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
    }
    if let Some(emoji) = caller.reaction.as_ref().filter(|_| state.settings.calls.reactions) {
        // Beside the button for a hidden screen.
        let aside = if caller.hidden { edge * 2.0 } else { 0.0 };
        badge(rect.right_top() + vec2(-edge - aside, edge), emoji);
    }
}

/// One large tile, with the others in a strip beside it.
fn spotlight(area: Rect, count: usize) -> Vec<Rect> {
    let gap = 8.0;
    let strip = (area.width() * 0.2).clamp(90.0, 220.0);
    let others = count - 1;
    let height = ((area.height() - gap * (others as f32 - 1.0)) / others as f32).min(strip * 9.0 / 16.0).max(1.0);
    let main = Rect::from_min_max(area.min, area.max - vec2(strip + gap, 0.0));
    std::iter::once(main).chain((0..others).map(|i| Rect::from_min_size(egui::pos2(area.right() - strip, area.top() + i as f32 * (height + gap)), vec2(strip, height)))).collect()
}

pub(super) fn ringing(ui: &mut Ui, state: &State, out: &mut Vec<Command>) {
    let Some(ring) = &state.ringing else { return };
    // Gone once the caller gives up or we answer on another device.
    let Some(room) = state.rooms.iter().find(|r| r.id == ring.room && (ring.direct || (!r.in_call.is_empty() && !r.in_call.contains(&state.me.user_id)))) else { return };
    let p = palette(ui.ctx());
    egui::Area::new(egui::Id::unique("ringing")).order(egui::Order::Foreground).anchor(Align2::RIGHT_TOP, vec2(-20.0, 72.0)).show(ui.ctx(), |ui| {
        Frame::popup(ui.style()).corner_radius(12).inner_margin(Margin::same(18)).show(ui, |ui| {
            ui.label(RichText::new(tf("{} is calling", &[&ring.caller])).family(theme::bold_family()));
            ui.label(RichText::new(if ring.video { t("Video call") } else { t("Voice call") }).small().color(p.muted));
            ui.horizontal(|ui| {
                if primary(ui, t("Answer"), 90.0) {
                    if state.timeline.room != room.id { out.push(Command::OpenRoom(room.id.clone())); }
                    out.push(if ring.direct { Command::AnswerDirectCall } else { Command::StartCall { room: room.id.clone(), video: ring.video } });
                }
                if ui.button(RichText::new(t("Decline")).color(p.alert)).clicked() { out.push(Command::DeclineCall); }
            });
        });
    });
}

/// Splits the area into the arrangement with the largest 16:9 tiles.
pub(super) fn grid(area: Rect, count: usize) -> Vec<Rect> {
    if count == 0 { return Vec::new(); }
    let gap = 8.0;
    let cell = |columns: usize| { let rows = count.div_ceil(columns); vec2((area.width() - gap * (columns - 1) as f32) / columns as f32, (area.height() - gap * (rows - 1) as f32) / rows as f32) };
    let columns = (1..=count).max_by(|a, b| { let used = |c: usize| { let s = cell(c); s.x.min(s.y * 16.0 / 9.0) }; used(*a).total_cmp(&used(*b)) }).unwrap_or(1);
    let size = cell(columns).max(vec2(1.0, 1.0));
    (0..count).map(|i| Rect::from_min_size(area.min + vec2((i % columns) as f32 * (size.x + gap), (i / columns) as f32 * (size.y + gap)), size)).collect()
}

