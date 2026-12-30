//! Calls: who is in them, and the controls. Arranged as in Element Call.
use super::*;
use crate::call::engine::Shown;

const REACTIONS: [&str; 19] = ["👍", "🎉", "👏", "❤️", "😂", "🐶", "🐱", "💡", "🦗", "👎", "😵‍💫", "👌", "🥰", "😄", "🦌", "🤘", "👋", "🥁", "🛎️"];

/// Before a call: what is switched on from the start.
#[derive(Clone, Default)]
pub(super) struct Lobby { pub room: String, pub mic: bool, pub camera: bool }

/// Someone, one of their devices, and whether it is about the screen they share.
type Who = (String, String, bool);

/// How the call is arranged. Kept while the call lasts.
#[derive(Default)]
pub(super) struct Stage {
    /** Muted again when the space bar is let go. */ talking: bool,
    /** Nothing but the call is in the window. */ pub full: bool,
    /** The call floats, and the conversation is where it was. */ pub small: bool,
    /** One is large and the others are beside it. Without a choice that is so while a screen is shared. */ spotlight: Option<bool>,
    chosen: Option<Who>,
    /** How wide each tile is right now, in pixels. */ pub now: Shown,
    /** What the call was told last. */ pub told: Option<Shown>,
}

type Tile<'a> = (&'a Caller, bool);

fn key(tile: &Tile) -> Who { (tile.0.user_id.clone(), tile.0.device_id.clone(), tile.1) }

fn mine(caller: &Caller, state: &State) -> bool { caller.user_id == state.me.user_id && caller.device_id == state.me.device_id }

impl Interface {
    /// A small window that keeps a call in reach while reading elsewhere. It can be dragged around.
    pub(super) fn floating_call(&mut self, ui: &mut Ui, call: &Call, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let area = ui.ctx().content_rect();
        let frame = Frame::new().fill(p.page).stroke(Stroke::new(1.0, p.line)).corner_radius(16).shadow(egui::Shadow { offset: [0, 4], blur: 20, spread: 0, color: Color32::from_black_alpha(64) });
        egui::Window::new("floating-call").title_bar(false).resizable(true).collapsible(false).frame(frame).default_pos(area.right_bottom() - vec2(380.0, 370.0)).default_size(vec2(340.0, 290.0)).min_size(vec2(260.0, 200.0)).max_size(vec2(720.0, 560.0)).constrain(true).show(ui.ctx(), |ui| {
            let room = state.rooms.iter().find(|r| r.id == call.room);
            Panel::top("floating-title").exact_size(48.0).show_separator_line(false).frame(Frame::new().inner_margin(Margin::symmetric(8, 0))).show(ui, |ui| ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if icon_button(ui, Icon::Back, t("Return to call"), 32.0).clicked() { self.stage.small = false; if state.timeline.room != call.room { self.open(call.room.clone(), out); } }
                if let Some(room) = room {
                    avatar(ui, &room.id, &room.name, state.face(room), 24.0, pics);
                    ui.add(egui::Label::new(RichText::new(bidi::line(&room.name)).family(theme::bold_family())).truncate());
                }
            }));
            let rect = ui.available_rect_before_wrap();
            // Whoever shares a screen, or else whoever speaks.
            let people = &call.people;
            let shown = people.iter().find(|c| c.screen.is_some()).map(|c| (c, true)).or_else(|| people.iter().find(|c| c.speaking && !mine(c, state)).or_else(|| people.iter().find(|c| !mine(c, state) && c.video.is_some())).or_else(|| people.iter().find(|c| !mine(c, state))).or_else(|| people.first()).map(|c| (c, false)));
            if let Some((caller, screen)) = shown {
                let inner = rect.shrink2(vec2(8.0, 0.0)).with_max_y(rect.bottom() - 52.0);
                tile(ui, inner, 12.0, caller, screen, state, pics);
                self.stage.now.insert((caller.user_id.clone(), caller.device_id.clone(), screen), width(ui, inner));
            }
            ui.allocate_rect(rect, Sense::hover());
            let size = 36.0;
            let foot = Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 44.0), rect.right_bottom());
            ui.scope_builder(egui::UiBuilder::new().max_rect(foot), |ui| ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add_space(((foot.width() - 3.0 * size - 16.0) / 2.0).max(0.0));
                if round(ui, if call.mic { Icon::Mic } else { Icon::MicOff }, if call.mic { t("Mute microphone") } else { t("Unmute microphone") }, size, !call.mic).clicked() { out.push(Command::MuteMicrophone(call.mic)); }
                if round(ui, if call.camera { Icon::Video } else { Icon::VideoOff }, if call.camera { t("Stop video") } else { t("Start video") }, size, !call.camera).clicked() { out.push(Command::Camera(!call.camera)); }
                if hang_up(ui, size).clicked() { out.push(Command::LeaveCall); }
            }));
        });
    }

    /// Where one sets the microphone and camera before joining.
    pub(super) fn door(&mut self, ui: &mut Ui, room: &RoomRow, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let mut lobby = self.lobby.clone().filter(|l| l.room == room.id).unwrap_or(Lobby { room: room.id.clone(), mic: true, camera: true });
        let whole = ui.max_rect();
        let small = whole.height() < 460.0;
        let size = if small { 36.0 } else { 48.0 };
        let foot = if small { 16.0 } else { 32.0 };
        let below = Rect::from_min_max(egui::pos2(whole.left(), whole.bottom() - size - 2.0 * foot), whole.right_bottom());
        ui.scope_builder(egui::UiBuilder::new().max_rect(below.shrink2(vec2(0.0, foot))), |ui| ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.add_space(((whole.width() - 2.0 * (size * 1.8) - size - 32.0) / 2.0).max(0.0));
            let settings = &state.settings;
            if device_button(ui, true, lobby.mic, size, &state.hardware.microphones, &state.hardware.speakers, &[], settings, out) { lobby.mic = !lobby.mic; }
            if device_button(ui, false, lobby.camera, size, &[], &[], &state.hardware.cameras, settings, out) { lobby.camera = !lobby.camera; }
            if round(ui, Icon::Settings, t("Settings"), size, false).clicked() { self.show_settings(preferences::Page::calls(state), out); }
        }));
        let above = whole.with_max_y(below.top());
        let tall = (whole.height() / 2.0).min(above.height() - 40.0).max(120.0);
        let wide = (tall * 16.0 / 9.0).min(above.width() - 48.0).max(100.0);
        let view = Rect::from_center_size(above.center(), vec2(wide, tall));
        ui.painter().rect_filled(view, 16, p.hover);
        let name = if state.me.name.is_empty() { &state.me.user_id } else { &state.me.name };
        let camera = lobby.camera && state.call.is_none();
        self.seen = camera;
        if camera && let Preview::Seen(frame) = &state.preview { picture(ui, view, 16.0, frame, "call:preview", true, state.settings.calls.mirror, pics); }
        else { paint_avatar(ui, Rect::from_center_size(view.center() - vec2(0.0, 14.0), egui::Vec2::splat(tall.min(wide) * 0.45)), &state.me.user_id, name, state.me.avatar.as_deref(), pics); }
        if camera && let Preview::Failed(reason) = &state.preview {
            let text = RichText::new(tf("Can't show the camera: {}", &[&i18n::said(reason)])).size(14.0).color(p.muted);
            let top = Rect::from_min_size(view.min + vec2(16.0, 12.0), vec2(view.width() - 32.0, 40.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(top), |ui| ui.vertical_centered(|ui| ui.add(egui::Label::new(text).truncate())));
        }
        let shade = egui::Shape::gradient_rect(Rect::from_min_max(egui::pos2(view.left(), view.bottom() - 110.0), egui::pos2(view.right(), view.bottom() - 16.0)), egui::Direction::TopDown, [p.hover.gamma_multiply(0.0), p.page.gamma_multiply(0.8)]);
        ui.painter().add(shade);
        ui.painter().rect_filled(Rect::from_min_max(egui::pos2(view.left(), view.bottom() - 16.0), view.right_bottom()), CornerRadius { nw: 0, ne: 0, sw: 16, se: 16 }, p.page.gamma_multiply(0.8));
        let names = room.in_call.iter().map(|u| named(state, u)).collect::<Vec<_>>().join(", ");
        let said = if names.is_empty() { t("Nobody is here yet").to_owned() } else { tf("In the call: {}", &[&names]) };
        let galley = { let mut job = egui::text::LayoutJob::simple_singleline(said, FontId::new(15.0, theme::medium_family()), p.muted); job.wrap = egui::text::TextWrapping::truncate_at_width(above.width() - 48.0); ui.painter().layout_job(job) };
        if view.top() - above.top() > 30.0 { ui.painter().galley(egui::pos2(view.center().x - galley.size().x / 2.0, view.top() - 34.0), galley, p.muted); }
        let button = Rect::from_center_size(egui::pos2(view.center().x, view.bottom() - 44.0), vec2(160.0, 48.0));
        let other = state.call.is_some();
        let go = ui.scope_builder(egui::UiBuilder::new().max_rect(button), |ui| ui.add_enabled(!other, egui::Button::new(RichText::new(t("Join call")).size(16.0).color(p.page).family(theme::bold_family())).fill(p.text).stroke(Stroke::NONE).min_size(button.size()))).inner;
        if go.on_disabled_hover_text(t("Leave the other call first.")).clicked() {
            out.push(Command::StartCall { room: room.id.clone(), video: lobby.camera });
            if !lobby.mic { out.push(Command::MuteMicrophone(true)); }
            self.lobby = None;
            self.stage.small = false;
            return;
        }
        self.lobby = Some(lobby);
    }
}

/// How many pixels wide someone is drawn. In steps, so that dragging an edge doesn't ask for a new size all the time.
fn width(ui: &Ui, rect: Rect) -> u32 { (rect.width().min(rect.height() * 16.0 / 9.0) * ui.ctx().pixels_per_point() / 160.0).ceil().max(1.0) as u32 * 160 }

fn hang_up(ui: &mut Ui, size: f32) -> egui::Response {
    let p = palette(ui.ctx());
    let (rect, leave) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    leave.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Leave call")));
    ui.painter().circle_filled(rect.center(), size / 2.0, if leave.hovered() || leave.has_focus() { p.alert.lerp_to_gamma(p.text, 0.15) } else { p.alert });
    icon::paint(ui.painter(), icon::within(rect, (size * 0.5).max(20.0)), Icon::HangUp, p.on_alert);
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

/// The microphone or camera, with a smaller button beside it that leads to the devices. Returns whether it was switched.
#[expect(clippy::too_many_arguments)]
fn device_button(ui: &mut Ui, sound: bool, on: bool, size: f32, microphones: &[(String, String)], speakers: &[(String, String)], cameras: &[(String, String)], settings: &crate::settings::Settings, out: &mut Vec<Command>) -> bool {
    let p = palette(ui.ctx());
    let extra = if size > 40.0 { 36.0 } else { 28.0 };
    let (whole, _) = ui.allocate_exact_size(vec2(size + extra, size), Sense::hover());
    ui.painter().rect_filled(whole, size / 2.0, p.hover);
    let (icon, label) = match (sound, on) { (true, true) => (Icon::Mic, t("Mute microphone")), (true, false) => (Icon::MicOff, t("Unmute microphone")), (false, true) => (Icon::Video, t("Stop video")), (false, false) => (Icon::VideoOff, t("Start video")) };
    let left = Rect::from_min_size(whole.min, vec2(size, size));
    let switched = ui.scope_builder(egui::UiBuilder::new().max_rect(left).id_salt(("device", sound)), |ui| round(ui, icon, label, size, !on)).inner.clicked();
    let arrow = ui.interact(Rect::from_min_max(egui::pos2(left.right(), whole.top()), whole.right_bottom()), ui.scope_id().with(("devices", sound)), Sense::click());
    let label = if sound { t("Microphone") } else { t("Camera") };
    arrow.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tf("Choose devices: {}", &[label])));
    if arrow.clicked() { out.push(Command::FindDevices); }
    let open = egui::Popup::is_id_open(ui.ctx(), arrow.id.with("popup"));
    icon::paint(ui.painter(), Rect::from_center_size(arrow.rect.center() - vec2(3.0, 0.0), vec2(20.0, 20.0)), if open { Icon::Up } else { Icon::Down }, if arrow.hovered() || open { p.text } else { p.muted });
    egui::Popup::menu(&arrow).align(egui::RectAlign::TOP).gap(8.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(296.0);
        ScrollArea::vertical().max_height((ui.ctx().content_rect().height() * 0.6).min(480.0)).show(ui, |ui| {
            let mut new = settings.clone();
            let group = |ui: &mut Ui, label, list: &[(String, String)], value: &mut String| {
                menu_title(ui, label);
                if choice(ui, value.is_empty(), t("Like the system")) { value.clear(); }
                for (id, name) in list { if choice(ui, value == id, name) { value.clone_from(id); } }
            };
            if sound { group(ui, t("Speaker"), speakers, &mut new.speaker); group(ui, t("Microphone"), microphones, &mut new.microphone); }
            else {
                group(ui, t("Camera"), cameras, &mut new.camera);
                menu_title(ui, t("Background"));
                Frame::new().inner_margin(Margin::symmetric(16, 4)).show(ui, |ui| backgrounds(ui, &mut new));
            }
            if new != *settings { out.push(Command::Configure(new)); }
        });
    });
    ui.advance_cursor_after_rect(whole);
    switched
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

    /// The whole call: the tiles, and the controls below them.
    pub fn show(&mut self, ui: &mut Ui, call: &Call, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let raised = call.people.iter().any(|c| c.hand && mine(c, state));
        self.keys(ui, call, raised, out);
        let whole = ui.max_rect();
        ui.painter().rect_filled(whole, 0, p.page);
        // The same steps as in Element Call.
        let pad = if whole.height() <= 400.0 { 12.0 } else if whole.height() <= 800.0 { 20.0 } else { 32.0 };
        let size = if whole.width() < 560.0 || whole.height() <= 400.0 { 36.0 } else { 48.0 };
        let foot = Rect::from_min_max(egui::pos2(whole.left(), whole.bottom() - size - 2.0 * pad), whole.right_bottom());
        let area = Rect::from_min_max(whole.min + vec2(0.0, if whole.height() <= 400.0 { 8.0 } else { 20.0 }), foot.right_top());

        // A shared screen is a tile of its own, ahead of the cameras.
        let mut tiles: Vec<Tile> = call.people.iter().filter(|c| c.screen.is_some()).map(|c| (c, true)).collect();
        let screens = !tiles.is_empty();
        // Those with a hand up come first, so they aren't overlooked.
        let mut people: Vec<&Caller> = call.people.iter().collect();
        people.sort_by_key(|c| !c.hand);
        tiles.extend(people.into_iter().map(|c| (c, false)));
        let spotlight = self.spotlight.unwrap_or(screens) && tiles.len() > 1;
        self.controls(ui, foot.shrink2(vec2(24.0, pad)), size, call, raised, spotlight, state, out);
        self.word(ui, foot, call);

        if spotlight {
            let main = self.chosen.as_ref().and_then(|c| tiles.iter().position(|t| key(t) == *c))
                .or_else(|| tiles.iter().position(|t| t.1)).or_else(|| tiles.iter().position(|t| t.0.speaking && !mine(t.0, state))).or_else(|| tiles.iter().position(|t| !mine(t.0, state))).unwrap_or(0);
            let first = tiles.remove(main);
            tiles.insert(0, first);
            let (main, side, across) = beside(area);
            let ratio = main.width() / main.height();
            let fit = vec2(if ratio > 17.0 / 9.0 { main.height() * 17.0 / 9.0 } else { main.width() }, if ratio < 4.0 / 3.0 { main.width() * 0.75 } else { main.height() });
            self.one(ui, Rect::from_center_size(main.center(), if first.1 { main.size() } else { fit }), 20.0, &first, true, 0.0, call, state, pics, out);
            // The others are in a strip, of which only the part in sight costs anything.
            let (step, count) = (if across { 200.0 } else { 155.0 }, (tiles.len() - 1) as f32);
            let long = count * step - 20.0;
            ui.scope_builder(egui::UiBuilder::new().max_rect(side).id_salt("strip"), |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                let scroll = if across { ScrollArea::horizontal() } else { ScrollArea::vertical() };
                scroll.auto_shrink(false).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded).show_viewport(ui, |ui, view| {
                    let room = if across { side.width() } else { side.height() };
                    let lead = ((room - long) / 2.0).max(0.0);
                    let (whole, _) = ui.allocate_exact_size(if across { vec2(long.max(room), side.height()) } else { vec2(side.width(), long.max(room)) }, Sense::hover());
                    for (i, one) in tiles[1..].iter().enumerate() {
                        let at = lead + i as f32 * step;
                        let seen = if across { at + 180.0 > view.left() && at < view.right() } else { at + 135.0 > view.top() && at < view.bottom() };
                        if !seen { continue; }
                        let rect = Rect::from_min_size(whole.min + if across { vec2(at, 0.0) } else { vec2(0.0, at) }, vec2(180.0, 135.0));
                        self.one(ui, rect, 16.0, one, false, 0.0, call, state, pics, out);
                    }
                });
            });
        } else if tiles.len() == 2 && !screens && tiles.iter().any(|t| mine(t.0, state)) {
            // Two people: the other one is as large as possible, with the own picture in a corner.
            let first = usize::from(mine(tiles[0].0, state));
            let main = grid(area, 1)[0];
            let small = if main.width() < 480.0 || main.height() < 300.0 { vec2(120.0, 90.0) } else { vec2(180.0, 135.0) };
            self.one(ui, main, 16.0, &tiles[first], true, small.x + 12.0, call, state, pics, out);
            let corner = Rect::from_min_size(main.right_bottom() - small - vec2(12.0, 12.0), small);
            ui.painter().rect_filled(corner.expand(2.0), 18, p.page);
            self.one(ui, corner, 16.0, &tiles[1 - first], false, 0.0, call, state, pics, out);
        } else {
            let places = grid(area, tiles.len());
            let end = places.last().map_or(0.0, |r| r.bottom() - area.top());
            ui.scope_builder(egui::UiBuilder::new().max_rect(area).id_salt("grid"), |ui| ScrollArea::vertical().auto_shrink(false).show_viewport(ui, |ui, view| {
                let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), end.max(area.height() - 1.0)), Sense::hover());
                let shift = whole.min - area.min;
                for (one, place) in tiles.iter().zip(places) {
                    if place.bottom() - area.top() < view.top() || place.top() - area.top() > view.bottom() { continue; }
                    self.one(ui, place.translate(shift), 16.0, one, false, 0.0, call, state, pics, out);
                }
            }));
        }
        ui.allocate_rect(whole, Sense::hover());
    }

    /// How the call is doing, at the lower left. What needs attention is said above the tiles.
    fn word(&self, ui: &mut Ui, foot: Rect, call: &Call) {
        let p = palette(ui.ctx());
        let ringing = call.direct && call.people.len() < 2;
        let (icon, said, loud) = if call.held { (Icon::Pause, t("You put the call on hold"), true) } else if call.waiting { (Icon::Pause, t("They put you on hold"), true) } else if call.deaf { (Icon::VolumeOff, t("You don't hear anyone"), true) } else if ringing { (Icon::BellSolid, t("Ringing…"), true) } else if !call.connected { (Icon::Restart, t("Connecting…"), true) } else if call.encrypted { (Icon::LockSolid, t("End-to-end encrypted"), false) } else { (Icon::LockOff, t("Not end-to-end encrypted"), false) };
        // There is no room for more than the most important.
        if !loud && foot.width() < 900.0 { ui.interact(Rect::from_min_size(foot.min, vec2(1.0, 1.0)), ui.scope_id().with("word"), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, said)); return; }
        let text = ui.painter().layout_no_wrap(said.to_owned(), FontId::new(13.0, theme::medium_family()), if loud { p.page } else { p.muted });
        let size = vec2(text.size().x + 44.0, 32.0);
        let rect = if loud { Rect::from_center_size(egui::pos2(foot.center().x, foot.top() - 28.0), size) } else { Rect::from_min_size(egui::pos2(foot.left() + 24.0, foot.center().y - 16.0), size) };
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Middle, ui.scope_id().with("word")));
        let painter = if loud { &painter } else { ui.painter() };
        if loud { painter.rect_filled(rect, 16, p.text); }
        icon::paint(painter, Rect::from_center_size(rect.left_center() + vec2(20.0, 0.0), vec2(18.0, 18.0)), icon, if loud { p.page } else { p.muted });
        painter.galley(egui::pos2(rect.left() + 34.0, rect.center().y - text.size().y / 2.0), text, p.muted);
        ui.interact(rect, ui.scope_id().with("word"), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, said));
    }

    #[expect(clippy::too_many_arguments)]
    fn controls(&mut self, ui: &mut Ui, foot: Rect, size: f32, call: &Call, raised: bool, spotlight: bool, state: &State, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let gap = if size > 40.0 { 16.0 } else { 8.0 };
        let extra = if size > 40.0 { 36.0 } else { 28.0 };
        // Two with devices, then sharing, the hand or holding, the layout, more, and leaving.
        let wide = 7.0 * size + 2.0 * extra + 6.0 * gap;
        ui.scope_builder(egui::UiBuilder::new().max_rect(foot).id_salt("controls"), |ui| ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.add_space(((foot.width() - wide) / 2.0 - gap).max(0.0));
            if device_button(ui, true, call.mic, size, &call.microphones, &call.speakers, &[], &state.settings, out) { out.push(Command::MuteMicrophone(call.mic)); }
            if device_button(ui, false, call.camera, size, &[], &[], &call.cameras, &state.settings, out) { out.push(Command::Camera(!call.camera)); }
            let share = round(ui, Icon::Screen, if call.sharing { t("Stop sharing screen") } else { t("Share screen") }, size, call.sharing);
            // Where the desktop has no chooser of its own, there is a list.
            if call.sharing || call.screens.is_empty() { if share.clicked() { out.push(Command::ShareScreen(!call.sharing)); } }
            else { egui::Popup::menu(&share).align(egui::RectAlign::TOP).gap(8.0).show(|ui| { ui.set_width(296.0); ScrollArea::vertical().max_height(320.0).show(ui, |ui| for (id, name) in &call.screens { if item(ui, Icon::Screen, name, p.text).clicked() { out.push(Command::ShareFrom(id.clone())); ui.close(); } }) }); }
            if !call.direct {
                let react = round(ui, if raised { Icon::Hand } else { Icon::Emoji }, t("Raise hand or send reaction"), size, raised);
                egui::Popup::menu(&react).align(egui::RectAlign::TOP).gap(8.0).show(|ui| {
                    ui.set_width(330.0);
                    Frame::new().inner_margin(Margin::symmetric(12, 4)).show(ui, |ui| ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        let (rect, hand) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::click());
                        let label = if raised { t("Lower hand") } else { t("Raise hand") };
                        hand.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
                        ui.painter().circle(rect.center(), 21.5, if raised { p.text } else if hand.hovered() { p.raised } else { p.page }, Stroke::new(1.0, p.border));
                        icon::paint(ui.painter(), icon::within(rect, 24.0), Icon::Hand, if raised { p.page } else { p.text });
                        if hand.on_hover_text(label).clicked() { out.push(Command::RaiseHand(!raised)); ui.close(); }
                        for emoji in REACTIONS {
                            let (rect, one) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::click());
                            one.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, emoji));
                            ui.painter().circle_filled(rect.center(), 22.0, if one.hovered() || one.has_focus() { p.raised } else { p.hover });
                            ui.painter().text(rect.center(), Align2::CENTER_CENTER, emoji, FontId::new(22.0, theme::face_family(emoji)), p.text);
                            if one.clicked() { out.push(Command::CallReaction(emoji.into())); ui.close(); }
                        }
                    }));
                });
            } else if ui.add_enabled_ui(call.connected, |ui| round(ui, if call.held { Icon::Play } else { Icon::Pause }, if call.held { t("Go on with the call") } else { t("Put on hold") }, size, call.held)).inner.clicked() { out.push(Command::HoldCall(!call.held)); }
            let layout = round(ui, if spotlight { Icon::Spotlight } else { Icon::Grid }, t("Adjust view"), size, false);
            egui::Popup::menu(&layout).align(egui::RectAlign::TOP).gap(8.0).show(|ui| {
                ui.set_min_width(200.0);
                menu_title(ui, t("Adjust view"));
                for (on, label) in [(false, t("Grid")), (true, t("Spotlight"))] { if choice(ui, spotlight == on, label) { self.spotlight = Some(on); self.chosen = None; ui.close(); } }
            });
            let more = round(ui, Icon::More, t("More"), size, false);
            egui::Popup::menu(&more).align(egui::RectAlign::TOP).gap(8.0).show(|ui| {
                ui.set_width(280.0);
                if item(ui, if self.full { Icon::FullScreenExit } else { Icon::FullScreen }, if self.full { t("Exit full window") } else { t("Fill the window") }, p.text).clicked() { self.full = !self.full; ui.close(); }
                if item(ui, Icon::PopOut, t("Minimise call"), p.text).clicked() { self.small = true; self.full = false; ui.close(); }
                separator(ui);
                let mut deaf = call.deaf;
                if switch_row(ui, Some(Icon::VolumeOff), t("Don't let me hear anyone"), &mut deaf) { out.push(Command::Deafen(deaf)); }
                let mut settings = state.settings.clone();
                switch_row(ui, Some(Icon::VideoOutline), t("Mirror my video"), &mut settings.calls.mirror);
                switch_row(ui, Some(Icon::Emoji), t("Show reactions"), &mut settings.calls.reactions);
                if settings != state.settings { out.push(Command::Configure(settings)); }
            });
            if hang_up(ui, size).clicked() { self.full = false; out.push(Command::LeaveCall); }
        }));
    }

    /// One tile, with all that can be done to it. At its lower right so much is `taken` by something else.
    #[expect(clippy::too_many_arguments)]
    fn one(&mut self, ui: &mut Ui, rect: Rect, radius: f32, one: &Tile, large: bool, taken: f32, call: &Call, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let (caller, screen) = *one;
        tile(ui, rect, radius, caller, screen, state, pics);
        self.now.insert(key(one), width(ui, rect));
        let id = ui.scope_id().with(("tile", key(one)));
        let response = ui.interact(rect, id, Sense::click());
        if response.double_clicked() { self.full = !self.full; }
        else if response.clicked() && call.people.len() > 1 && !large { self.spotlight = Some(true); self.chosen = Some(key(one)); }
        let other = !mine(caller, state);
        let act = |hide: bool| Command::HideScreen { user: caller.user_id.clone(), device: caller.device_id.clone(), on: hide };
        let menu = |ui: &mut Ui, out: &mut Vec<Command>| {
            ui.set_width(270.0);
            if !call.direct {
                let mut quiet = caller.silenced;
                if switch_row(ui, Some(Icon::MicOff), t("Mute for me"), &mut quiet) { out.push(Command::Silence { user: caller.user_id.clone(), device: caller.device_id.clone(), on: quiet }); }
            }
            let mut percent = if caller.loudness == 0 { 100 } else { caller.loudness };
            Frame::new().inner_margin(Margin::symmetric(16, 6)).show(ui, |ui| ui.horizontal(|ui| {
                let (spot, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                icon::paint(ui.painter(), icon::within(spot, 20.0), Icon::VolumeOn, p.muted);
                ui.spacing_mut().slider_width = 130.0;
                if ui.add(egui::Slider::new(&mut percent, 5..=200).suffix("%")).on_hover_text(t("Volume")).changed() { out.push(Command::Loudness { user: caller.user_id.clone(), device: caller.device_id.clone(), percent }); }
            }));
            if (caller.screen.is_some() || caller.hidden) && item(ui, if caller.hidden { Icon::Eye } else { Icon::EyeOff }, if caller.hidden { t("Watch their screen") } else { t("Stop watching this screen") }, p.text).clicked() { out.push(act(!caller.hidden)); ui.close(); }
        };
        if other { response.context_menu(|ui| menu(ui, out)); }
        // The buttons at the lower right. What hides a screen, or brings it back, is always there.
        let size = if rect.height() < 160.0 { 26.0 } else { 32.0 };
        let mut end = rect.right_bottom() - vec2(8.0 + taken, 8.0);
        let mut button = |ui: &mut Ui, name: &str, icon, label| {
            let place = Rect::from_min_max(end - vec2(size, size), end);
            end.x -= size + 6.0;
            ui.scope_builder(egui::UiBuilder::new().id_salt((name, key(one))).max_rect(place), |ui| corner(ui, icon, label, size)).inner
        };
        let over = ui.rect_contains_pointer(rect);
        if other && screen { if button(ui, "watch", Icon::EyeOff, t("Stop watching this screen")).clicked() { out.push(act(true)); } }
        else if other && caller.hidden && button(ui, "watch", Icon::Screen, t("Watch their screen")).clicked() { out.push(act(false)); }
        if large && (over || self.full) && button(ui, "full", if self.full { Icon::FullScreenExit } else { Icon::FullScreen }, if self.full { t("Exit full window") } else { t("Fill the window") }).clicked() { self.full = !self.full; }
        let known = ui.scope_id().with(("options-open", key(one)));
        let was = ui.data(|d| d.get_temp::<bool>(known)).unwrap_or(false);
        if other && !screen && (over || was) {
            let more = button(ui, "options", Icon::More, t("Options"));
            let open = egui::Popup::menu(&more).align(egui::RectAlign::TOP_END).show(|ui| menu(ui, out)).is_some();
            if open != was { ui.data_mut(|d| d.insert_temp(known, open)); }
        }
        if caller.open { response.on_hover_text(t("Something they send isn't encrypted, although this call is. It isn't played, as somebody else could have put it there.")); }
    }
}

/// One of the round buttons below a call. It is filled where something is switched away from the usual.
fn round(ui: &mut Ui, icon: Icon, label: &str, size: f32, on: bool) -> egui::Response {
    let p = palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let over = response.hovered() || response.has_focus();
    let (fill, edge, color) = if on { let c = if over { p.muted } else { p.text }; (c, c, p.page) } else { (if over { p.hover } else { p.page }, if over { p.muted } else { p.border }, p.text) };
    ui.painter().circle(rect.center(), size / 2.0 - 0.5, fill, Stroke::new(1.0, edge));
    icon::paint(ui.painter(), icon::within(rect, if size > 40.0 { 24.0 } else { 20.0 }), icon, color);
    response.on_hover_text(label)
}

/// A button on a tile.
fn corner(ui: &mut Ui, icon: Icon, label: &str, size: f32) -> egui::Response {
    let p = palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    ui.painter().circle_filled(rect.center(), size / 2.0, if response.hovered() || response.has_focus() { p.text } else { p.page });
    icon::paint(ui.painter(), icon::within(rect, 20.0_f32.min(size - 8.0)), icon, if response.hovered() || response.has_focus() { p.page } else { p.text });
    response.on_hover_text(label)
}

/// Draws a picture into a place of another shape. Faces fill it, unless too much of them would be cut off. Of screens nothing may be missing.
#[expect(clippy::too_many_arguments)]
fn picture(ui: &Ui, rect: Rect, radius: f32, frame: &crate::model::Frame, key: &str, face: bool, mirror: bool, pics: &mut Pictures) {
    let texture = pics.upload(ui.ctx(), key, frame);
    let (shape, of) = (rect.width() / rect.height(), frame.width as f32 / frame.height as f32);
    let (mut side, mut place) = (Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), rect);
    if face && (shape > 1.0) == (of > 1.0) {
        side = Rect::from_center_size(side.center(), if of > shape { vec2(shape / of, 1.0) } else { vec2(1.0, of / shape) });
    } else { place = Rect::from_center_size(rect.center(), if of > shape { vec2(rect.width(), rect.width() / of) } else { vec2(rect.height() * of, rect.height()) }); }
    if mirror { (side.min.x, side.max.x) = (side.max.x, side.min.x); }
    egui::Image::new(&texture).uv(side).corner_radius(radius).paint_at(ui, place);
}

/// Someone's camera or screen, or their face in place of it.
fn tile(ui: &Ui, rect: Rect, radius: f32, caller: &Caller, screen: bool, state: &State, pics: &mut Pictures) {
    let p = palette(ui.ctx());
    let small = rect.height() < 160.0;
    let member = state.members.iter().find(|m| m.user_id == caller.user_id);
    let name = member.map_or(caller.user_id.as_str(), |m| &m.name);
    ui.painter().rect_filled(rect, radius, p.hover);
    match if screen { &caller.screen } else { &caller.video } {
        Some(frame) => {
            let mirror = mine(caller, state) && !screen && state.settings.calls.mirror;
            picture(ui, rect, radius, frame, &format!("call:{}:{}:{screen}", caller.user_id, caller.device_id), !screen, mirror, pics);
        }
        // In a small tile the name needs the lower part.
        None => {
            let face = rect.width().min(rect.height()) * 0.5;
            let at = rect.center() - vec2(0.0, if small { 10.0 } else { 0.0 });
            if caller.speaking { ui.painter().circle_filled(at, face / 2.0 + (face * 0.09).max(4.0), p.accent.gamma_multiply(0.25)); }
            paint_avatar(ui, Rect::from_center_size(at, vec2(face, face)), &caller.user_id, name, member.and_then(|m| m.avatar.as_deref()), pics);
        }
    }
    let edge = if screen { None } else if caller.speaking { Some((p.accent, 4.0)) } else if caller.hand { Some((Color32::from_rgb(0xe9, 0xb0, 0x20), 4.0)) } else if ui.rect_contains_pointer(rect) { Some((p.field, 2.0)) } else { None };
    if let Some((color, wide)) = edge { ui.painter().rect_stroke(rect, radius, Stroke::new(if small { f32::min(wide, 3.0) } else { wide }, color), egui::StrokeKind::Inside); }

    let note = if caller.open { t(", not encrypted") } else if caller.silenced { t(", muted for you") } else if !caller.connected { t(", connecting") } else if caller.locked { t(", waiting for key") } else { "" };
    let quiet = caller.muted || caller.silenced;
    let color = if caller.open { p.on_alert } else { p.text };
    let buttons = if caller.hidden || screen { 44.0 } else { 0.0 };
    let mut job = egui::text::LayoutJob::simple_singleline(if screen { tf("{}'s screen", &[name]) } else { format!("{name}{note}") }, FontId::new(13.0, theme::medium_family()), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 60.0 - buttons).max(10.0));
    let galley = ui.painter().layout_job(job);
    let margin = if small { 8.0 } else { 12.0 };
    let label = Rect::from_min_size(rect.left_bottom() + vec2(margin, -margin - 28.0), vec2(galley.size().x + 40.0, 28.0));
    ui.painter().rect_filled(label, 14, if caller.open { p.alert } else { p.page });
    icon::paint(ui.painter(), Rect::from_center_size(label.left_center() + vec2(16.0, 0.0), vec2(20.0, 20.0)), if screen { Icon::Screen } else if caller.silenced { Icon::VolumeOff } else if quiet { Icon::MicOff } else { Icon::Mic }, if caller.open { color } else if quiet && !screen { p.muted } else { p.text });
    ui.painter().galley(egui::pos2(label.left() + 29.0, label.center().y - galley.size().y / 2.0), galley, color);
    if quiet && !screen { ui.interact(label, ui.scope_id().with(("quiet", &caller.user_id, &caller.device_id)), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, t("Microphone off"))); }
    if state.settings.developer && let Some(frame) = if screen { &caller.screen } else { &caller.video } { ui.painter().text(rect.left_top() + vec2(12.0, 12.0), Align2::LEFT_TOP, format!("{}×{}", frame.width, frame.height), FontId::monospace(11.0), p.text); }
    if screen { return; }
    // At the upper right: a hand that is up, and what was sent a moment ago.
    let high = if small { 26.0 } else { 36.0 };
    let mut right = rect.right() - margin;
    let mut badge = |emoji: &str, words: &str| {
        let text = ui.painter().layout_no_wrap(words.to_owned(), FontId::new(13.0, theme::bold_family()), p.text);
        let size = vec2(if words.is_empty() { high } else { high + text.size().x + 10.0 }, high);
        let place = Rect::from_min_size(egui::pos2(right - size.x, rect.top() + margin), size);
        ui.painter().rect_filled(place, high / 2.0, p.page);
        ui.painter().text(place.left_center() + vec2(high / 2.0, 0.0), Align2::CENTER_CENTER, emoji, FontId::new(high * 0.55, theme::face_family(emoji)), p.text);
        ui.painter().galley(egui::pos2(place.left() + high - 2.0, place.center().y - text.size().y / 2.0), text, p.text);
        right = place.left() - 6.0;
    };
    if let Some(emoji) = caller.reaction.as_ref().filter(|_| state.settings.calls.reactions) { badge(emoji, ""); }
    if caller.hand {
        let mut words = String::new();
        if state.settings.calls.hand_timer && caller.hand_since > 0 {
            let up = now_ms().saturating_sub(caller.hand_since) / 1000;
            words = format!("{}:{:02}", up / 60, up % 60);
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        badge("✋", &words);
    }
}

/// Room for one large tile, and for a strip with the others: beside it, or below where there isn't enough width.
fn beside(area: Rect) -> (Rect, Rect, bool) {
    let gap = 20.0;
    if area.width() < 620.0 && area.height() > 330.0 {
        let strip = Rect::from_min_max(egui::pos2(area.left() + gap, area.bottom() - 135.0), egui::pos2(area.right() - gap, area.bottom()));
        return (Rect::from_min_max(area.min + vec2(gap, 0.0), egui::pos2(area.right() - gap, strip.top() - gap)), strip, true);
    }
    let strip = Rect::from_min_max(egui::pos2(area.right() - gap - 180.0, area.top()), egui::pos2(area.right() - gap, area.bottom()));
    (Rect::from_min_max(area.min + vec2(gap, 0.0), egui::pos2(strip.left() - gap, area.bottom())).intersect(area), strip, false)
}

pub(super) fn ringing(ui: &mut Ui, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
    let Some(ring) = &state.ringing else { return };
    // Gone once the caller gives up or we answer on another device.
    let Some(room) = state.rooms.iter().find(|r| r.id == ring.room && (ring.direct || (!r.in_call.is_empty() && !r.in_call.contains(&state.me.user_id)))) else { return };
    let p = palette(ui.ctx());
    let kept = egui::Id::unique(("ringing-video", &ring.event_id));
    egui::Area::new(egui::Id::unique("ringing")).order(egui::Order::Foreground).anchor(Align2::LEFT_TOP, vec2(84.0, 16.0)).show(ui.ctx(), |ui| {
        Frame::popup(ui.style()).corner_radius(12).inner_margin(Margin::same(16)).show(ui, |ui| {
            ui.set_width(320.0);
            ui.spacing_mut().item_spacing.y = 12.0;
            let mut video = ui.data(|d| d.get_temp::<bool>(kept)).unwrap_or(ring.video);
            ui.horizontal(|ui| {
                let (spot, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                icon::paint(ui.painter(), spot, if ring.video { Icon::Video } else { Icon::Voice }, p.muted);
                ui.label(RichText::new(if !ring.direct && !room.direct { t("Group call started") } else if ring.video { t("Incoming video call") } else { t("Incoming voice call") }).size(16.0).family(theme::bold_family()));
            });
            Frame::new().fill(p.hover).corner_radius(8).inner_margin(Margin::same(12)).show(ui, |ui| ui.horizontal(|ui| {
                ui.set_width(ui.available_width());
                avatar(ui, &room.id, &room.name, state.face(room), 32.0, pics);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add(egui::Label::new(RichText::new(bidi::line(&room.name)).family(theme::bold_family())).truncate());
                    if room.name != ring.caller { ui.add(egui::Label::new(RichText::new(tf("{} is calling", &[&ring.caller])).small().color(p.muted)).truncate()); }
                });
            }));
            if ring.video && switch(ui, &mut video, t("Join with video"), "").changed() { ui.data_mut(|d| d.insert_temp(kept, video)); }
            ui.horizontal(|ui| {
                let half = (ui.available_width() - 8.0) / 2.0;
                if labelled(ui, Icon::Close, t("Decline"), half, false) { out.push(Command::DeclineCall); }
                if labelled(ui, Icon::Check, if ring.direct { t("Accept") } else { t("Join") }, half, true) {
                    if state.timeline.room != room.id { out.push(Command::OpenRoom(room.id.clone())); }
                    out.push(if ring.direct { Command::AnswerDirectCall } else { Command::StartCall { room: room.id.clone(), video } });
                }
            });
        });
    });
}

/// Arranges tiles as Element Call does: as many columns as make good use of the area, and no tile too small or too flat.
/// What doesn't fit goes on below.
pub(super) fn grid(area: Rect, count: usize) -> Vec<Rect> {
    if count == 0 { return Vec::new(); }
    let (width, height) = (area.width().max(1.0), area.height().max(1.0));
    let gap = if width < 800.0 { 16.0 } else { 20.0 };
    let least = ((width * height).sqrt() / 8.0 + 125.0).powi(2);
    let page = (count as f32).min(width * height / least).max(1.0);
    let mut columns = page.min((width / height / (4.0 / 3.0) * page).sqrt().round()).max(1.0).floor();
    let mut rows = page / columns;
    // If all of them fit, none may hang off the bottom.
    if page >= count as f32 { rows = rows.ceil(); columns = (count as f32 / rows).ceil(); }
    let mut size = vec2((width - (columns + 1.0) * gap) / columns, (height - (rows - 1.0) * gap) / rows).max(vec2(1.0, 1.0));
    if size.x / size.y > 17.0 / 9.0 { size.x = size.y * 17.0 / 9.0; } else if size.x / size.y < 4.0 / 3.0 { size.y = size.x * 0.75; }
    let columns = columns as usize;
    let lines = count.div_ceil(columns);
    let top = area.top() + ((height - lines as f32 * (size.y + gap) + gap) / 2.0).max(0.0);
    (0..count).map(|i| {
        let line = i / columns;
        // The last line stands in the middle.
        let here = if line + 1 == lines { count - line * columns } else { columns };
        let left = area.center().x - (here as f32 * (size.x + gap) - gap) / 2.0;
        Rect::from_min_size(egui::pos2(left + (i % columns) as f32 * (size.x + gap), top + line as f32 * (size.y + gap)), size)
    }).collect()
}
