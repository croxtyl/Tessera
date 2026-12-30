//! Small pieces that many places share, in the shapes that Compound gives them.
use super::*;

/// How wide a row may be. While a menu finds out its own width, rows don't ask for any.
pub(super) fn across(ui: &Ui) -> f32 { if ui.is_sizing_pass() { 0.0 } else { ui.available_width() } }

/// Rows of a menu touch each other.
pub(super) fn tight(ui: &mut Ui) { if ui.stack().contained_in(egui::UiKind::Menu) { ui.spacing_mut().item_spacing.y = 0.0; } }

/// A line between groups of a menu.
pub(super) fn separator(ui: &mut Ui) {
    tight(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(across(ui), 17.0), Sense::hover());
    ui.painter().hline(rect.shrink2(vec2(16.0, 0.0)).x_range(), rect.center().y, Stroke::new(1.0, palette(ui.ctx()).line));
}

/// Words above a group of a menu.
pub(super) fn menu_title(ui: &mut Ui, text: &str) {
    tight(ui);
    let p = palette(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(across(ui), 34.0), Sense::hover());
    ui.painter().text(rect.left_center() + vec2(16.0, -2.0), Align2::LEFT_CENTER, text, FontId::new(13.0, theme::bold_family()), p.muted);
    ui.painter().hline(rect.shrink2(vec2(16.0, 0.0)).x_range(), rect.bottom() - 3.0, Stroke::new(1.0, p.line));
}

fn row(ui: &mut Ui, label: &str, icon: Option<Icon>) -> egui::Response {
    tight(ui);
    let p = palette(ui.ctx());
    let button = egui::Button::new(RichText::new(label).family(theme::medium_family()).color(if ui.is_enabled() { p.text } else { p.faint })).frame_when_inactive(false).min_size(vec2(across(ui), 40.0)).with_class(theme::ROW);
    let response = ui.add(if icon.is_some() { button.with_class(theme::ICON) } else { button });
    if let Some(icon) = icon { icon::paint(ui.painter(), icon::before(response.rect), icon, p.muted); }
    response
}

/// One of several choices in a menu.
pub(super) fn choice(ui: &mut Ui, on: bool, label: &str) -> bool {
    let p = palette(ui.ctx());
    let response = row(ui, label, None);
    let at = response.rect.right_center() - vec2(26.0, 0.0);
    ui.painter().circle(at, 9.5, if on { p.accent } else { p.page }, Stroke::new(1.0, if on { p.accent } else { p.field }));
    if on { ui.painter().circle_filled(at, 4.0, p.on_accent); }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, label));
    response.clicked()
}

/// A row of a menu that can have a tick at its end.
pub(super) fn ticked(ui: &mut Ui, on: bool, label: &str) -> bool {
    let p = palette(ui.ctx());
    let response = row(ui, label, None);
    if on { icon::paint(ui.painter(), Rect::from_center_size(response.rect.right_center() - vec2(26.0, 0.0), vec2(22.0, 22.0)), Icon::Check, p.text); }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
    response.clicked()
}

fn paint_switch(ui: &Ui, rect: Rect, on: bool, over: bool) {
    let p = palette(ui.ctx());
    let enabled = ui.is_enabled();
    let (fill, edge) = if !enabled { (if on { p.faint } else { p.hover }, p.border) } else if on { (p.accent, p.accent) } else { (p.page, if over { p.text } else { p.field }) };
    ui.painter().rect(rect, rect.height() / 2.0, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let r = rect.height() / 2.0 - 4.0;
    let x = if on { rect.right() - 4.0 - r } else { rect.left() + 4.0 + r };
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), r, if on { p.on_accent } else if enabled { p.muted } else { p.faint });
}

/// A row that switches something on and off. Returns whether that happened.
pub(super) fn switch_row(ui: &mut Ui, icon: Option<Icon>, label: &str, on: &mut bool) -> bool {
    let response = row(ui, label, icon);
    paint_switch(ui, Rect::from_center_size(response.rect.right_center() - vec2(34.0, 0.0), vec2(36.0, 20.0)), *on, response.hovered());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, label));
    if response.clicked() { *on = !*on; }
    response.clicked()
}

/// A switch with words next to it, and more words below them if there are any.
pub(super) fn switch(ui: &mut Ui, on: &mut bool, label: &str, more: &str) -> egui::Response {
    let p = palette(ui.ctx());
    let width = ui.available_width();
    let text = |ui: &Ui, text: &str, font: FontId, color| ui.painter().layout(text.to_owned(), font, color, (width - 52.0).max(60.0));
    let title = text(ui, label, FontId::new(15.0, theme::medium_family()), if ui.is_enabled() { p.text } else { p.faint });
    let below = (!more.is_empty()).then(|| text(ui, more, FontId::proportional(13.0), p.muted));
    let tall = title.size().y + below.as_ref().map_or(0.0, |b| b.size().y + 2.0);
    let (rect, mut response) = ui.allocate_exact_size(vec2(width.min(title.size().x.max(below.as_ref().map_or(0.0, |b| b.size().x)) + 52.0), tall.max(24.0)), Sense::click());
    if response.clicked() { *on = !*on; response.mark_changed(); }
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *on, label));
    if ui.is_rect_visible(rect) {
        let high = title.size().y;
        paint_switch(ui, Rect::from_min_size(rect.min + vec2(0.0, (high - 20.0) / 2.0), vec2(36.0, 20.0)), *on, response.hovered() || response.has_focus());
        ui.painter().galley(rect.min + vec2(48.0, 0.0), title, p.text);
        if let Some(below) = below { ui.painter().galley(rect.min + vec2(48.0, high + 2.0), below, p.muted); }
    }
    response
}

/// A row that opens another menu.
pub(super) fn submenu(ui: &mut Ui, icon: Icon, label: &str, add: impl FnOnce(&mut Ui)) {
    let p = palette(ui.ctx());
    let button = egui::Button::new(RichText::new(label).family(theme::medium_family())).min_size(vec2(across(ui), 40.0)).with_class(theme::ROW).with_class(theme::ICON);
    let (response, _) = egui::containers::menu::SubMenuButton::from_button(button).ui(ui, |ui| { ui.set_min_width(200.0); add(ui); });
    icon::paint(ui.painter(), icon::before(response.rect), icon, p.muted);
    icon::paint(ui.painter(), Rect::from_center_size(response.rect.right_center() - vec2(20.0, 0.0), vec2(20.0, 20.0)), Icon::Right, p.faint);
}

/// A pill with an icon in front of its words. The filled one is for what most people want here.
pub(super) fn labelled(ui: &mut Ui, icon: Icon, label: &str, width: f32, filled: bool) -> bool {
    let p = palette(ui.ctx());
    let color = if !ui.is_enabled() { p.faint } else if filled { p.page } else { p.text };
    let text = ui.painter().layout_no_wrap(label.to_owned(), FontId::new(15.0, theme::bold_family()), color);
    let (rect, response) = ui.allocate_exact_size(vec2(width.max(text.size().x + 60.0), 36.0), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let over = response.hovered() || response.has_focus();
    let (fill, edge) = if filled { let c = if !enabled { p.raised } else if over { p.muted } else { p.text }; (c, c) } else { (if over { p.hover } else { p.page }, if over { p.muted } else { p.border }) };
    ui.painter().rect(rect, 18, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let left = rect.center().x - (text.size().x + 28.0) / 2.0;
    icon::paint(ui.painter(), Rect::from_center_size(egui::pos2(left + 10.0, rect.center().y), vec2(20.0, 20.0)), icon, color);
    ui.painter().galley(egui::pos2(left + 28.0, rect.center().y - text.size().y / 2.0), text, color);
    response.clicked()
}

/// Underlined words that do something.
pub(super) fn text_button(ui: &mut Ui, label: &str) -> bool { text_link(ui, label, 15.0).clicked() }

pub(super) fn text_link(ui: &mut Ui, label: &str, size: f32) -> egui::Response {
    let p = palette(ui.ctx());
    let text = ui.painter().layout_no_wrap(label.to_owned(), FontId::new(size, theme::bold_family()), p.text);
    let (rect, response) = ui.allocate_exact_size(text.size() + vec2(8.0, 6.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if response.hovered() || response.has_focus() { ui.painter().rect_filled(rect, 99, p.hover); }
    let at = rect.center() - text.size() / 2.0;
    ui.painter().hline(at.x..=at.x + text.size().x, at.y + text.size().y - 1.0, Stroke::new(1.0, p.text));
    ui.painter().galley(at, text, p.text);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A dark pill that floats over the lower end of a list.
pub(super) fn float(ui: &mut Ui, over: Rect, icon: Icon, label: &str) -> bool {
    let p = palette(ui.ctx());
    let text = ui.painter().layout_no_wrap(label.to_owned(), FontId::new(13.0, theme::medium_family()), p.page);
    let rect = Rect::from_center_size(egui::pos2(over.center().x, over.bottom() - 34.0), vec2(text.size().x + 56.0, 36.0));
    let response = ui.interact(rect, ui.scope_id().with(label), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    ui.painter().rect_filled(rect, 18, if response.hovered() { p.muted } else { p.text });
    icon::paint(ui.painter(), Rect::from_center_size(rect.left_center() + vec2(24.0, 0.0), vec2(20.0, 20.0)), icon, p.page);
    ui.painter().galley(egui::pos2(rect.left() + 40.0, rect.center().y - text.size().y / 2.0), text, p.page);
    response.clicked()
}

/// Words above a part of a settings page.
pub(super) fn headline(ui: &mut Ui, text: &str) {
    ui.add_space(18.0);
    ui.label(RichText::new(text).size(18.0).family(theme::bold_family()));
    ui.add_space(4.0);
}

/// One of several cards to choose from. `add` draws what the choice looks like.
pub(super) fn card(ui: &mut Ui, size: egui::Vec2, on: bool, label: &str, add: impl FnOnce(&Ui, Rect)) -> bool {
    let p = palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, label));
    let over = response.hovered() || response.has_focus();
    ui.painter().rect(rect, 8, p.page, Stroke::new(if on { 2.0 } else { 1.0 }, if on { p.accent } else if over { p.muted } else { p.border }), egui::StrokeKind::Inside);
    let foot = rect.with_min_y(rect.bottom() - 42.0);
    add(ui, rect.with_max_y(foot.top()).shrink(2.0));
    let at = foot.left_center() + vec2(22.0, 0.0);
    ui.painter().circle(at, 8.5, if on { p.accent } else { p.page }, Stroke::new(1.0, if on { p.accent } else { p.field }));
    if on { ui.painter().circle_filled(at, 3.5, p.on_accent); }
    line(ui, foot.left_center() + vec2(40.0, 0.0), foot.width() - 48.0, label, FontId::new(15.0, theme::medium_family()), p.text);
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// What a bar across the window or a room is about.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone { Info, Good, Bad }

/// A bar with an icon, words, and whatever `add` puts at its end.
pub(super) fn bar(ui: &mut Ui, name: impl std::hash::Hash + std::fmt::Debug, tone: Tone, text: &str, below: bool, add: impl FnOnce(&mut Ui)) {
    let p = palette(ui.ctx());
    let (fill, color, icon) = match tone { Tone::Info => (p.page.lerp_to_gamma(p.link, 0.08), p.link, Icon::Info), Tone::Good => (p.tint, p.accent, Icon::CheckCircle), Tone::Bad => (p.alarm, p.alert, Icon::Alert) };
    let panel = if below { Panel::bottom(egui::Id::unique(name)) } else { Panel::top(egui::Id::unique(name)) };
    panel.show_separator_line(false).frame(Frame::new().fill(fill).inner_margin(Margin::symmetric(16, 10))).show(ui, |ui| {
        let rect = ui.max_rect();
        ui.painter().hline(rect.x_range().expand(16.0), if below { rect.top() - 10.0 } else { ui.min_rect().bottom() }, Stroke::new(1.0, color.gamma_multiply(0.3)));
        ui.horizontal_wrapped(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(24.0, 32.0), Sense::hover());
            icon::paint(ui.painter(), icon::within(rect, 24.0), icon, color);
            ui.label(RichText::new(text).family(theme::medium_family()).color(if tone == Tone::Info { p.text } else { color }));
            add(ui);
        });
    });
}

/// A card at the upper left that asks for something.
pub(super) fn toast(ui: &mut Ui, name: &str, icon: Icon, title: &str, add: impl FnOnce(&mut Ui)) {
    let p = palette(ui.ctx());
    egui::Area::new(egui::Id::unique(("toast", name))).order(egui::Order::Middle).anchor(Align2::LEFT_TOP, vec2(84.0, 16.0)).show(ui.ctx(), |ui| Frame::popup(ui.style()).inner_margin(Margin::same(16)).show(ui, |ui| {
        ui.set_width(320.0);
        ui.spacing_mut().item_spacing.y = 12.0;
        ui.horizontal(|ui| {
            let (spot, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            icon::paint(ui.painter(), spot, icon, p.muted);
            ui.add(egui::Label::new(RichText::new(title).size(17.0).family(theme::bold_family())).wrap());
        });
        add(ui);
    }));
}

/// A small pill that tells something.
pub(super) fn pill(ui: &mut Ui, icon: Option<Icon>, label: &str, fill: Color32, color: Color32) -> egui::Response {
    let text = ui.painter().layout_no_wrap(label.to_owned(), FontId::new(13.0, theme::medium_family()), color);
    let lead = if icon.is_some() { 20.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 24.0 + lead, 28.0), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label));
    ui.painter().rect_filled(rect, 14, fill);
    if let Some(icon) = icon { icon::paint(ui.painter(), Rect::from_center_size(rect.left_center() + vec2(20.0, 0.0), vec2(16.0, 16.0)), icon, color); }
    ui.painter().galley(egui::pos2(rect.left() + 12.0 + lead, rect.center().y - text.size().y / 2.0), text, color);
    response
}
