//! Choosing emoji, by looking or by name.
use egui::{Button, RichText, ScrollArea, TextEdit, Ui, vec2};
use super::{Pictures, t};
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

/// Returns the emoji that was picked. A right click offers skin tones.
pub(super) fn picker(ui: &mut Ui, recent: &[String], pics: &mut Pictures) -> Option<Pick> {
    let id = ui.scope_id().with("emoji-search");
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    ui.set_width(330.0);
    let field = ui.add(TextEdit::singleline(&mut text).hint_text(t("Search emoji")).align(egui::Align2::LEFT_CENTER).desired_width(f32::INFINITY));
    if ui.memory(|m| m.focused().is_none()) { field.request_focus(); }
    let (mut picked, mut own) = (None, None);
    let wanted = text.trim().trim_matches(':').to_lowercase();
    let stickers: &[Sticker] = &pics.state.stickers;
    let packs: Vec<&Sticker> = stickers.iter().filter(|s| s.inline && (wanted.is_empty() || s.code.to_lowercase().contains(&wanted) || s.name.to_lowercase().contains(&wanted))).collect();
    const ROW: usize = 9;
    let mut grid = |ui: &mut Ui, list: &[&'static emojis::Emoji]| for row in list.chunks(ROW) { ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 2.0; for e in row {
        let button = ui.add(Button::new(RichText::new(e.as_str()).size(20.0).family(super::theme::face_family(e.as_str()))).frame(false).min_size(vec2(33.0, 32.0))).on_hover_text(e.name());
        if button.clicked() { picked = Some(e.as_str().to_owned()); }
        if let Some(tones) = e.skin_tones() { button.context_menu(|ui| { ui.horizontal(|ui| for tone in tones { if ui.button(RichText::new(tone.as_str()).size(20.0).family(super::theme::face_family(tone.as_str()))).clicked() { picked = Some(tone.as_str().to_owned()); ui.close(); } }); }); }
    } }); };
    ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
        for pack in packs.chunk_by(|a, b| a.pack == b.pack) {
            ui.label(RichText::new(&pack[0].pack).small());
            for row in pack.chunks(ROW) { ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 2.0; for sticker in row {
                let (rect, response) = ui.allocate_exact_size(vec2(33.0, 32.0), egui::Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &sticker.code));
                if response.hovered() { ui.painter().rect_filled(rect, 6, ui.visuals().widgets.hovered.weak_bg_fill); }
                if ui.is_rect_visible(rect) && let Some(texture) = pics.get(ui.ctx(), &sticker.source, 64) { egui::Image::new(&texture).paint_at(ui, rect.shrink(4.0)); }
                if response.on_hover_text(format!(":{}:", sticker.code)).clicked() { own = Some((*sticker).clone()); }
            } }); }
        }
        if !text.trim().is_empty() {
            let found = search(&text, 90);
            if found.is_empty() && packs.is_empty() { ui.label(t("No emoji found")); }
            grid(ui, &found);
            return;
        }
        let recent: Vec<_> = recent.iter().filter_map(|e| emojis::get(e)).take(ROW * 2).collect();
        if !recent.is_empty() { ui.label(RichText::new(t("Recent")).small()); grid(ui, &recent); }
        for group in emojis::Group::iter() {
            let list: Vec<_> = group.emojis().collect();
            egui::CollapsingHeader::new(title(group)).default_open(group == emojis::Group::SmileysAndEmotion).show(ui, |ui| grid(ui, &list));
        }
    });
    let picked = own.map(Pick::Own).or(picked.map(Pick::Plain));
    ui.data_mut(|d| if picked.is_some() { d.remove::<String>(id); } else { d.insert_temp(id, text); });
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
