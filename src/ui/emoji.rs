//! Choosing emoji, by looking or by name.
use egui::{Align2, Button, FontId, Frame, RichText, ScrollArea, Sense, Stroke, Ui, vec2};
use super::{Pictures, t, theme::{self, palette}};
use crate::model::Sticker;

/// What was chosen: an emoji that everybody has, or a picture from a pack.
pub enum Pick { Plain(String), Own(Sticker) }

fn title(group: emojis::Group) -> &'static str {
    use emojis::Group as G;
    match group {
        G::SmileysAndEmotion => t("Smileys"), G::PeopleAndBody => t("People"), G::AnimalsAndNature => t("Nature"), G::FoodAndDrink => t("Food"),
        G::TravelAndPlaces => t("Places"), G::Activities => t("Activities"), G::Objects => t("Objects"), G::Symbols => t("Symbols"), G::Flags => t("Flags"),
    }
}

/// Emoji whose name or shortcode contains the text, best matches first.
pub fn search(text: &str, most: usize) -> Vec<&'static emojis::Emoji> {
    let text = text.trim().trim_matches(':').to_lowercase();
    let mut found: Vec<_> = emojis::iter().filter_map(|e| {
        let rank = e.shortcodes().map(|s| if s == text { 0 } else if s.starts_with(&text) { 1 } else if s.contains(&text) { 2 } else { 9 }).min().unwrap_or(9).min(if e.name().contains(&text) { 3 } else { 9 });
        (rank < 9).then_some((rank, e))
    }).collect();
    found.sort_by_key(|f| f.0);
    found.into_iter().take(most).map(|f| f.1).collect()
}

/// What a line of the list has.
enum Line<'a> { Title(&'a str), Plain(Vec<&'static emojis::Emoji>), Own(&'a [&'a Sticker]) }

const ROW: usize = 8;
const CELL: f32 = 38.0;
const QUICK: [&str; 8] = ["👍", "👎", "😄", "🎉", "😕", "❤️", "🚀", "👀"];

/// Returns the emoji that was picked. A right click offers skin tones.
pub(super) fn picker(ui: &mut Ui, recent: &[String], pics: &mut Pictures) -> Option<Pick> {
    let p = palette(ui.ctx());
    let id = ui.scope_id().with("emoji-search");
    let (mut text, mut goal) = ui.data(|d| d.get_temp::<(String, Option<usize>)>(id)).unwrap_or_default();
    ui.set_width(340.0);
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let groups: Vec<emojis::Group> = emojis::Group::iter().collect();
    // One picture for each group leads there.
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        for (i, group) in groups.iter().enumerate() {
            let face = group.emojis().next().map_or("", |e| e.as_str());
            let (rect, response) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title(*group)));
            if response.hovered() || response.has_focus() { ui.painter().rect_filled(rect, 8, p.hover); }
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, face, FontId::new(17.0, theme::face_family(face)), p.text);
            if response.on_hover_text(title(*group)).clicked() { goal = Some(i); text.clear(); }
        }
    });
    let (rule, _) = ui.allocate_exact_size(vec2(340.0, 1.0), Sense::hover());
    ui.painter().rect_filled(rule, 0, p.line);
    Frame::new().inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
        let field = super::search_field(ui, &mut text, t("Search emoji"), None);
        if ui.memory(|m| m.focused().is_none()) { field.request_focus(); }
    });
    let wanted = text.trim().trim_matches(':').to_lowercase();
    let stickers: &[Sticker] = &pics.state.stickers;
    let packs: Vec<&Sticker> = stickers.iter().filter(|s| s.inline && (wanted.is_empty() || s.code.to_lowercase().contains(&wanted) || s.name.to_lowercase().contains(&wanted))).collect();
    let mut lines = Vec::new();
    let mut starts = Vec::new();
    for pack in packs.chunk_by(|a, b| a.pack == b.pack) { lines.push(Line::Title(&pack[0].pack)); lines.extend(pack.chunks(ROW).map(Line::Own)); }
    let add = |lines: &mut Vec<Line>, list: Vec<&'static emojis::Emoji>| lines.extend(list.chunks(ROW).map(|r| Line::Plain(r.to_vec())));
    if wanted.is_empty() {
        let recent: Vec<_> = recent.iter().filter_map(|e| emojis::get(e)).take(ROW * 2).collect();
        if !recent.is_empty() { lines.push(Line::Title(t("Frequently Used"))); add(&mut lines, recent); }
        for group in &groups { starts.push(lines.len()); lines.push(Line::Title(title(*group))); add(&mut lines, group.emojis().collect()); }
    } else {
        add(&mut lines, search(&text, 96));
        if lines.is_empty() { lines.push(Line::Title(t("No emoji found"))); }
    }
    let tall = |line: &Line| if matches!(line, Line::Title(_)) { 32.0 } else { CELL };
    let (mut picked, mut over) = (None, None);
    let height = (ui.ctx().content_rect().height() - 220.0).clamp(120.0, 300.0);
    let mut scroll = ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink([false, false]);
    if let Some(start) = goal.take().and_then(|g| starts.get(g)) { scroll = scroll.vertical_scroll_offset(lines[..*start].iter().map(tall).sum()); }
    scroll.show_viewport(ui, |ui, view| {
        let (whole, _) = ui.allocate_exact_size(vec2(328.0, lines.iter().map(tall).sum()), Sense::hover());
        let mut top = 0.0;
        for (n, line) in lines.iter().enumerate() {
            let at = whole.min + vec2(14.0, top);
            top += tall(line);
            // There are almost two thousand of them, so only those in sight are drawn.
            if top < view.top() || top - tall(line) > view.bottom() { continue; }
            let cell = |ui: &mut Ui, i: usize, label: &str| {
                let rect = egui::Rect::from_min_size(at + vec2(CELL * i as f32, 0.0), vec2(CELL, CELL));
                let response = ui.interact(rect, id.with((n, i)), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
                if response.hovered() || response.has_focus() { ui.painter().rect_filled(rect.shrink(1.0), 8, p.hover); }
                (rect, response)
            };
            match line {
                Line::Title(name) => { let shown = ui.painter().text(at + vec2(4.0, 18.0), Align2::LEFT_CENTER, name, FontId::new(15.0, theme::bold_family()), p.text); ui.interact(shown, id.with((n, "title")), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, *name)); }
                Line::Plain(row) => for (i, e) in row.iter().enumerate() {
                    let (rect, response) = cell(ui, i, e.as_str());
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, e.as_str(), FontId::new(23.0, theme::face_family(e.as_str())), p.text);
                    if response.hovered() { over = Some((e.as_str().to_owned(), e.name().to_owned(), e.shortcode().unwrap_or_default().to_owned())); }
                    if response.clicked() { picked = Some(Pick::Plain(e.as_str().to_owned())); }
                    if let Some(tones) = e.skin_tones() { response.context_menu(|ui| { Frame::new().inner_margin(egui::Margin::symmetric(8, 0)).show(ui, |ui| ui.horizontal(|ui| for tone in tones { if ui.add(Button::new(RichText::new(tone.as_str()).size(20.0).family(theme::face_family(tone.as_str()))).frame(false).min_size(vec2(34.0, 34.0))).clicked() { picked = Some(Pick::Plain(tone.as_str().to_owned())); ui.close(); } })); }); }
                },
                Line::Own(row) => for (i, sticker) in row.iter().enumerate() {
                    let (rect, response) = cell(ui, i, &sticker.code);
                    if let Some(texture) = pics.get(ui.ctx(), &sticker.source, 64) { egui::Image::new(&texture).paint_at(ui, rect.shrink(6.0)); }
                    if response.hovered() { over = Some((String::new(), sticker.name.clone(), sticker.code.clone())); }
                    if response.clicked() { picked = Some(Pick::Own((*sticker).clone())); }
                },
            }
        }
    });
    // Below there is what the pointer is on, or a few that are often wanted.
    let (foot, _) = ui.allocate_exact_size(vec2(340.0, 72.0), Sense::hover());
    ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, p.line));
    if let Some((face, name, code)) = over {
        ui.painter().text(foot.left_center() + vec2(34.0, 0.0), Align2::CENTER_CENTER, &face, FontId::new(32.0, theme::face_family(&face)), p.text);
        super::line(ui, foot.left_center() + vec2(64.0, -9.0), 260.0, &name, FontId::new(15.0, theme::bold_family()), p.text);
        super::line(ui, foot.left_center() + vec2(64.0, 11.0), 260.0, &format!(":{code}:"), FontId::proportional(13.0), p.muted);
    } else {
        super::line(ui, foot.min + vec2(18.0, 16.0), 300.0, t("Quick Reactions"), FontId::new(13.0, theme::bold_family()), p.muted);
        for (i, face) in QUICK.iter().enumerate() {
            let rect = egui::Rect::from_min_size(foot.min + vec2(14.0 + CELL * i as f32, 28.0), vec2(CELL, CELL));
            let response = ui.interact(rect, id.with(("quick", i)), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *face));
            if response.hovered() || response.has_focus() { ui.painter().rect_filled(rect.shrink(1.0), 8, p.hover); }
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, face, FontId::new(23.0, theme::face_family(face)), p.text);
            if response.clicked() { picked = Some(Pick::Plain((*face).to_owned())); }
        }
    }
    ui.data_mut(|d| if picked.is_some() { d.remove::<(String, Option<usize>)>(id); } else { d.insert_temp(id, (text, goal)); });
    picked
}

#[cfg(test)]
mod tests {
    #[test]
    fn emoji_are_found_by_name() {
        assert_eq!(super::search(":tada", 5)[0].as_str(), "🎉");
        assert_eq!(super::search("thumbsup", 5)[0].as_str(), "👍");
        assert!(super::search("nosuchthing", 5).is_empty());
    }
}
