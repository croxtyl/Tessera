//! Where messages are written.
use super::*;
use crate::slash::{self, Slash};
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};

#[derive(Default)]
pub(super) struct Composer {
    pub text: String, pub reply: Option<(String, String)>, pub editing: Option<String>, pub typing: bool,
    /// Names picked from the list, and whom they stand for.
    pub people: Vec<(String, String)>,
    /// Codes of small pictures from packs, and where these are.
    pub images: Vec<(String, String)>,
    /// Which suggestion is marked, and the text they were turned away for.
    chosen: usize, dismissed: Option<String>, cursor: usize, pub focus: bool, pub problem: Option<String>, history: Option<String>,
    /// What the encrypted store has of this, and when it was last changed.
    saved: String, changed: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct Offer { show: String, detail: String, insert: String, person: Option<String>, /** The code and place of a small picture. */ image: Option<(String, String)> }

/// The piece being typed that something can be suggested for, and where it starts.
fn piece(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let before = text.get(..cursor)?;
    let start = before.rfind(char::is_whitespace).map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
    let word = &before[start..];
    let ok = match word.chars().next()? { '@' => true, '#' => word.len() > 1, ':' => word.len() > 2 && word[1..].chars().all(|c| c.is_alphanumeric() || c == '_'), '/' => start == 0, _ => false };
    ok.then_some((start, word))
}

fn offers(state: &State, word: &str) -> Vec<Offer> {
    let (kind, rest) = word.split_at(1);
    let rest = rest.to_lowercase();
    match kind {
        "@" => {
            let mut found: Vec<Offer> = state.members.iter().filter(|m| m.user_id != state.me.user_id && (m.name.to_lowercase().split_whitespace().any(|w| w.starts_with(&rest)) || m.name.to_lowercase().starts_with(&rest) || m.user_id[1..].to_lowercase().starts_with(&rest)))
                .take(8).map(|m| Offer { show: m.name.clone(), detail: m.user_id.clone(), insert: format!("{} ", m.name), person: Some(m.user_id.clone()), image: None }).collect();
            if "room".starts_with(&rest) { found.push(Offer { show: "@room".into(), detail: t("Notify everyone").into(), insert: "@room ".into(), person: None, image: None }); }
            found
        }
        "#" => state.rooms.iter().filter(|r| r.membership == Membership::Joined && r.name.to_lowercase().contains(&rest)).take(8)
            .map(|r| Offer { show: r.name.clone(), detail: String::new(), insert: format!("https://matrix.to/#/{} ", r.id), person: None, image: None }).collect(),
        ":" if !state.settings.writing.suggest_emoji => Vec::new(),
        ":" => state.stickers.iter().filter(|s| s.inline && s.code.to_lowercase().contains(&rest)).take(4).map(|s| { let code = format!(":{}:", s.code); Offer { show: code.clone(), detail: s.pack.clone(), insert: format!("{code} "), person: None, image: Some((code, s.source.clone())) } }).chain(emoji::search(&rest, 8).into_iter().map(|e| Offer { show: format!("{} :{}:", e.as_str(), e.shortcode().unwrap_or(e.name())), detail: String::new(), insert: format!("{} ", e.as_str()), person: None, image: None })).collect(),
        _ => slash::COMMANDS.iter().filter(|c| c.0.starts_with(&rest)).take(10).map(|c| Offer { show: format!("/{} {}", c.0, t(c.1)), detail: t(c.2).into(), insert: format!("/{} ", c.0), person: None, image: None }).collect(),
    }
}

/// Emoticons and shortcodes that were typed out become emoji.
fn emojify(text: &str) -> String {
    text.split_inclusive(char::is_whitespace).map(|part| {
        let word = part.trim_end();
        let emoji = match word {
            ":)" | ":-)" => Some("🙂"), ":D" | ":-D" => Some("😄"), ":(" | ":-(" => Some("🙁"), ";)" | ";-)" => Some("😉"), "<3" => Some("❤️"), ":P" | ":-P" => Some("😛"), ":'(" => Some("😢"),
            _ => word.strip_prefix(':').and_then(|w| w.strip_suffix(':')).and_then(emojis::get_by_shortcode).map(|e| e.as_str()),
        };
        emoji.map_or_else(|| part.to_owned(), |e| format!("{e}{}", &part[word.len()..]))
    }).collect()
}

/// Turns picked names into links, longest first so none hides in another.
fn linked(text: &str, people: &[(String, String)]) -> String {
    let mut people: Vec<_> = people.iter().collect();
    people.sort_by_key(|p| std::cmp::Reverse(p.0.len()));
    let (mut out, mut rest) = (String::new(), text);
    'next: while let Some(c) = rest.chars().next() {
        let edge = out.chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        for (name, id) in people.iter().filter(|_| edge) {
            if let Some(after) = rest.strip_prefix(name.as_str()) && !after.starts_with(char::is_alphanumeric) {
                out.push_str(&format!("[{}](https://matrix.to/#/{id})", name.replace(['[', ']'], "")));
                rest = after;
                continue 'next;
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// Puts the pictures where their codes were typed.
fn pictured(text: &str, images: &[(String, String)]) -> String {
    let mut out = text.to_owned();
    for (i, (code, source)) in images.iter().enumerate() { if !images[..i].iter().any(|o| o.0 == *code) { out = out.replace(code, &links::emoji(code, source)); } }
    out
}

/// What goes around marked text when one of these is typed.
fn around(typed: &str) -> Option<(char, char)> { Some(match typed { "\"" => ('"', '"'), "'" => ('\'', '\''), "(" => ('(', ')'), "[" => ('[', ']'), "{" => ('{', '}'), "<" => ('<', '>'), "`" => ('`', '`'), "*" => ('*', '*'), "_" => ('_', '_'), "~" => ('~', '~'), _ => return None }) }

impl Composer {
    /// Empty, and waiting for the next words.
    pub fn ready() -> Self { Self { focus: true, ..Self::default() } }

    /// Goes on with what was written before a restart.
    pub fn restored(draft: &str) -> Self { Self { text: links::readable(draft), people: links::people(draft), images: links::emojis(draft), saved: draft.to_owned(), ..Self::ready() } }

    pub fn is_empty(&self) -> bool { self.text.trim().is_empty() && self.reply.is_none() && self.editing.is_none() }

    /// Keeps what is being written once there is a pause, or right away. Changes to sent messages aren't kept.
    pub fn keep(&mut self, room: &str, now: Option<f64>, out: &mut Vec<Command>) {
        if self.editing.is_some() || now.is_some_and(|n| n - self.changed < 1.0) { return; }
        let text = pictured(&linked(&self.text, &self.people), &self.images);
        if text == self.saved { return; }
        self.saved = text.clone();
        out.push(Command::Draft { room: room.into(), text });
    }

    pub fn edit(&mut self, id: String, text: String) { (self.text, self.editing, self.reply, self.focus) = (text, Some(id), None, true); }

    pub fn mention(&mut self, name: &str, user: &str) {
        if !self.text.is_empty() && !self.text.ends_with(char::is_whitespace) { self.text.push(' '); }
        self.text.push_str(name);
        self.text.push(' ');
        self.people.push((name.into(), user.into()));
        self.focus = true;
    }

    fn insert(&mut self, ctx: &egui::Context, id: egui::Id, from: usize, text: &str) {
        let to = self.cursor.min(self.text.len());
        self.text.replace_range(from..to, text);
        self.cursor = from + text.len();
        self.put_cursor(ctx, id);
    }

    fn put_cursor(&self, ctx: &egui::Context, id: egui::Id) {
        let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(self.text[..self.cursor].chars().count()))));
        state.store(ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
    }

    /// egui takes text to run from left to right. Where it doesn't, the cursor
    /// is drawn and placed by what the letters on screen stand for.
    fn steer(&mut self, ui: &mut Ui, id: egui::Id, edit: &egui::text_edit::TextEditOutput, p: theme::Palette) {
        let (galley, map) = turned_text(ui, &self.text, edit.galley.job.wrap.max_width / 2.0, p.text);
        let glyphs = || galley.rows.iter().flat_map(|r| r.row.glyphs.iter().map(move |g| (r.pos.y, r.row.size.y, r.pos.x + g.pos.x, g.advance_width)).chain(r.ends_with_newline.then_some((r.pos.y, r.row.size.y, r.pos.x + r.row.size.x, 0.0))));
        let origin = edit.galley_pos.to_vec2();
        if (edit.response.clicked() || edit.response.drag_started()) && let Some(at) = edit.response.interact_pointer_pos() {
            let at = at - origin;
            let far = |g: &(f32, f32, f32, f32)| (at.y - g.0 - g.1 / 2.0).abs() * 1000.0 + (at.x - g.2 - g.3 / 2.0).abs();
            let near = glyphs().zip(&map).min_by(|a, b| far(&a.0).total_cmp(&far(&b.0)));
            if let Some((g, (index, back))) = near {
                let after = (at.x > g.2 + g.3 / 2.0) != *back && g.3 > 0.0;
                self.cursor = self.text.char_indices().nth(index + usize::from(after)).map_or(self.text.len(), |i| i.0);
                self.put_cursor(ui.ctx(), id);
                return;
            }
        }
        let Some(range) = edit.cursor_range.filter(|_| edit.response.has_focus()) else { return };
        let cursor: usize = range.primary.index.into();
        // Before the letter it stands at, or behind the last one.
        let (wanted, behind) = if cursor < map.len() { (cursor, false) } else { (map.len().saturating_sub(1), true) };
        let Some((g, (_, back))) = glyphs().zip(&map).find(|(_, m)| m.0 == wanted) else { return };
        let x = if behind == *back { g.2 } else { g.2 + g.3 };
        ui.painter().vline(origin.x + x, origin.y + g.0..=origin.y + g.0 + g.1, Stroke::new(2.0, p.text));
    }

    /// What pressing Enter leads to.
    fn send(&mut self, state: &State, thread: bool, out: &mut Vec<Command>) -> Option<slash::Page> {
        // A code may also be the name of an emoji. What was picked counts, so it is out of the way meanwhile.
        let stand = |i: usize| char::from_u32(0xf0000 + i as u32).unwrap_or(' ').to_string();
        let mut text = self.text.trim().to_owned();
        if state.settings.writing.replace_emoji {
            for (i, image) in self.images.iter().enumerate() { text = text.replace(&image.0, &stand(i)); }
            text = emojify(&text);
            for (i, image) in self.images.iter().enumerate() { text = text.replace(&stand(i), &image.0); }
        }
        let text = pictured(&linked(&text, &self.people), &self.images);
        let reply = self.reply.as_ref().map(|r| r.0.clone());
        let mut page = None;
        if let Some(event_id) = self.editing.take() { out.push(Command::Edit { event_id, text, thread }); }
        else {
            match slash::parse(&text, state, reply.as_deref(), thread) {
                Some(Slash::Wrong(why)) => { self.problem = Some(why); return None; }
                Some(Slash::Do(commands)) => out.extend(commands),
                Some(Slash::Show(found)) => page = Some(found),
                None => out.push(Command::Send { text, reply_to: reply, thread }),
            }
        }
        *self = Self { typing: self.typing, focus: true, saved: std::mem::take(&mut self.saved), ..Self::default() };
        page
    }
}

/// Takes a key, unless Shift is held as well: egui alone would take Shift+Enter for Enter.
fn pressed(ui: &Ui, with: egui::Modifiers, wanted: Key) -> bool {
    ui.input_mut(|i| {
        let before = i.events.len();
        i.events.retain(|e| !matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. } if *key == wanted && !modifiers.shift && modifiers.matches_logically(with)));
        i.events.len() < before
    })
}

impl Interface {
    pub(super) fn composer(&mut self, ui: &mut Ui, thread: bool, hint: &str, state: &State, pics: &mut Pictures, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let id = egui::Id::unique(("composer-text", thread));
        let dictionary = if state.settings.spelling { self.dictionary(&state.settings.dictionary) } else { None };
        let Self { main, thread: side, dialog, spelling, .. } = self;
        let c = if thread { side } else { main };
        // Keys that are meant for a dialog must not send what stands here.
        let focused = matches!(dialog, Dialog::None) && ui.memory(|m| m.has_focus(id));
        let found = piece(&c.text, c.cursor).filter(|_| focused && c.dismissed.as_ref() != Some(&c.text)).map(|(start, word)| (start, offers(state, word))).filter(|f| !f.1.is_empty());
        let mut page = None;
        Panel::bottom(egui::Id::unique(("composer", thread))).show_separator_line(false).frame(Frame::new().inner_margin(Margin { left: 16, right: 16, top: 6, bottom: 12 })).show(ui, |ui| {
            if let Some(why) = &c.problem { ui.horizontal(|ui| { ui.colored_label(p.alert, why); }); }
            let context = if c.editing.is_some() { Some(t("Editing your message").to_owned()) } else { c.reply.as_ref().map(|(_, who)| tf("Replying to {}", &[who.lines().next().unwrap_or_default()])) };
            if let Some(text) = context { ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                icon::paint(ui.painter(), rect, if c.editing.is_some() { Icon::Edit } else { Icon::Reply }, p.muted);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, t("Cancel"), 28.0).clicked() { if c.editing.take().is_some() { c.text.clear(); } c.reply = None; }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(RichText::new(text).small().color(p.muted)).truncate()));
                });
            }); }
            if let Some((start, list)) = &found {
                c.chosen = c.chosen.min(list.len() - 1);
                let key = |k| pressed(ui, egui::Modifiers::NONE, k);
                if key(Key::ArrowDown) { c.chosen = (c.chosen + 1) % list.len(); }
                if key(Key::ArrowUp) { c.chosen = (c.chosen + list.len() - 1) % list.len(); }
                if key(Key::Escape) { c.dismissed = Some(c.text.clone()); }
                let mut take = (key(Key::Tab) || key(Key::Enter)).then_some(c.chosen);
                Frame::new().fill(p.page).stroke(Stroke::new(1.0, p.line)).corner_radius(8).inner_margin(Margin::same(6)).show(ui, |ui| for (i, offer) in list.iter().enumerate() {
                    let row = ui.horizontal(|ui| {
                        ui.set_min_width(ui.available_width());
                        let clicked = ui.add(egui::Button::selectable(i == c.chosen, &offer.show).with_class(theme::ROW)).clicked();
                        ui.add(egui::Label::new(RichText::new(&offer.detail).small().color(p.muted)).truncate());
                        clicked
                    });
                    if row.inner { take = Some(i); }
                });
                if let Some(offer) = take.and_then(|i| list.get(i)) {
                    if let Some(id) = &offer.person { c.people.push((offer.show.clone(), id.clone())); }
                    if let Some(image) = &offer.image { c.images.push(image.clone()); }
                    // As in a letter: the name first, then what it is about.
                    let colon = *start == 0 && offer.person.is_some() && state.settings.writing.colon;
                    c.insert(ui.ctx(), id, *start, &if colon { format!("{}: ", offer.insert.trim_end()) } else { offer.insert.clone() });
                    c.chosen = 0;
                }
            }
            if let Some(now) = state.recording.as_ref().filter(|_| c.history.is_some()) { recording(ui, now, c, thread, out); return; }
            c.history = None;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                // Says that others could read along.
                if state.rooms.iter().any(|r| r.id == state.timeline.room && !r.encrypted) {
                    let (rect, open) = ui.allocate_exact_size(vec2(24.0, 36.0), Sense::hover());
                    open.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, t("Not encrypted")));
                    icon::paint(ui.painter(), icon::within(rect, 20.0), Icon::LockOff, p.link);
                    open.on_hover_text(t("Not encrypted"));
                } else { ui.add_space(4.0); }
                // Taken before the editor sees it. With Shift it is left to the editor, which adds a line.
                let enter = if state.settings.enter_sends { egui::Modifiers::NONE } else { egui::Modifiers::COMMAND };
                let enter = focused && pressed(ui, enter, Key::Enter);
                if focused && c.text.is_empty() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowUp)) {
                    let rows = if thread { state.thread.as_ref().map(|t| &t.1.rows) } else { Some(&state.timeline.rows) };
                    let last = rows.into_iter().flatten().rev().find_map(|r| match r { Row::Message(m) if m.editable => match (&m.event_id, &m.body) { (Some(id), Body::Text { plain, .. }) => Some((id.clone(), plain.clone())), _ => None }, _ => None });
                    if let Some((id, text)) = last { c.edit(id, text); }
                }
                let wrong = dictionary.as_ref().map(|name| { let ctx = ui.ctx().clone(); spelling.check(name, &c.text, move || ctx.request_repaint()) }).unwrap_or_default();
                // What stands to the right of the text was measured the last time.
                let tail_id = id.with("tail");
                let tail = ui.data(|d| d.get_temp::<f32>(tail_id)).unwrap_or(136.0);
                let width = (ui.available_width() - tail).max(60.0);
                let turned = bidi::needed(&c.text);
                let mut layout = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
                    if bidi::needed(text.as_str()) { return turned_text(ui, text.as_str(), width, p.text).0; }
                    let mut job = LayoutJob::default();
                    let base = TextFormat { font_id: egui::TextStyle::Body.resolve(ui.style()), color: p.text, ..TextFormat::default() };
                    let (text, mut at) = (text.as_str(), 0);
                    // The text may be newer than the check, so ranges are tested.
                    for r in &wrong {
                        if r.start < at || text.get(r.clone()).is_none() { continue; }
                        job.append(&text[at..r.start], 0.0, base.clone());
                        job.append(&text[r.clone()], 0.0, TextFormat { underline: Stroke::new(1.5, p.alert), ..base.clone() });
                        at = r.end;
                    }
                    job.append(&text[at..], 0.0, base);
                    job.wrap.max_width = width;
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                // Typed over marked text, these go around it.
                if state.settings.writing.surround && focused && let Some(marked) = egui::text_edit::TextEditState::load(ui.ctx(), id).and_then(|s| s.cursor.char_range()).filter(|r| !r.is_empty()) {
                    let pair = ui.input_mut(|i| { let at = i.events.iter().position(|e| matches!(e, egui::Event::Text(typed) if around(typed).is_some()))?; if let egui::Event::Text(typed) = i.events.remove(at) { around(&typed) } else { None } });
                    if let Some((open, close)) = pair {
                        let range = marked.as_sorted_char_range();
                        let byte = |n: usize| c.text.char_indices().nth(n).map_or(c.text.len(), |i| i.0);
                        let (from, to) = (byte(range.start.into()), byte(range.end.into()));
                        c.text.insert(to, close);
                        c.text.insert(from, open);
                        c.cursor = to + open.len_utf8() + close.len_utf8();
                        c.put_cursor(ui.ctx(), id);
                    }
                }
                let before = c.text.clone();
                let edit = ScrollArea::vertical().id_salt("composer-scroll").min_scrolled_height(0.0).max_height(180.0).show(ui, |ui| { if turned { ui.visuals_mut().text_cursor.stroke = Stroke::NONE; } TextEdit::multiline(&mut c.text).id(id).desired_rows(1).min_size(vec2(0.0, 36.0)).align(egui::Align2::LEFT_CENTER).desired_width(width).hint_text(hint).frame(Frame::NONE).layouter(&mut layout).show(ui) }).inner;
                if turned { c.steer(ui, id, &edit, p); }
                if c.text != before { c.problem = None; c.dismissed = None; c.changed = ui.input(|i| i.time); ui.ctx().request_repaint_after(std::time::Duration::from_millis(1_100)); }
                if let Some(range) = edit.cursor_range { c.cursor = c.text.char_indices().nth(range.primary.index.into()).map_or(c.text.len(), |i| i.0); }
                if std::mem::take(&mut c.focus) { ui.memory_mut(|m| m.request_focus(id)); }
                if let Some(name) = &dictionary {
                    let word = wrong.iter().find(|r| r.contains(&c.cursor) || r.end == c.cursor).cloned();
                    edit.response.context_menu(|ui| match word.and_then(|r| c.text.get(r.clone()).map(|w| (r, w.to_owned()))) {
                        Some((range, word)) => {
                            for better in spelling.suggest(name, &word) { if ui.button(&better).clicked() { c.text.replace_range(range.clone(), &better); ui.close(); } }
                            if ui.button(t("It's correct")).clicked() { spelling.accept(&word); ui.close(); }
                        }
                        None => { ui.label(t("Put the cursor on an underlined word to correct it.")); }
                    });
                }
                let face = icon_button(ui, Icon::Emoji, t("Emoji"), 32.0);
                egui::Popup::menu(&face).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| if let Some(pick) = emoji::picker(ui, &state.recent_emoji, pics) {
                    let at = c.cursor.min(c.text.len());
                    match pick {
                        emoji::Pick::Plain(emoji) => { c.insert(ui.ctx(), id, at, &emoji); out.push(Command::UsedEmoji(emoji)); }
                        emoji::Pick::Own(own) => { let code = format!(":{}:", own.code); c.insert(ui.ctx(), id, at, &format!("{code} ")); c.images.push((code, own.source)); }
                    }
                    ui.close();
                });
                if face.clicked() { out.push(Command::LoadStickers); }
                // Whoever took over a verified person's account mustn't get to read this.
                let blocked = state.blocked();
                let ready = !c.text.trim().is_empty() && !blocked;
                if icon_button(ui, Icon::Attach, t("File"), 32.0).clicked() {
                    Interface::pick_files(ui.ctx(), &state.timeline.room, thread);
                }
                let more = icon_button(ui, Icon::More, t("Add"), 32.0);
                egui::Popup::menu(&more).show(|ui| {
                    if state.settings.writing.stickers && item(ui, Icon::Emoji, t("Sticker"), p.text).clicked() { ui.close(); out.push(Command::LoadStickers); *dialog = Dialog::Stickers { thread }; }
                    if !blocked && c.editing.is_none() && item(ui, Icon::Mic, t("Record a voice message"), p.text).clicked() { ui.close(); c.history = Some(String::new()); out.push(Command::Record); }
                    if state.settings.writing.polls && item(ui, Icon::Poll, t("Poll"), p.text).clicked() { ui.close(); *dialog = Dialog::Poll { question: String::new(), answers: vec![String::new(); 2], many: false, secret: false, thread }; }
                    if item(ui, Icon::Location, t("Location"), p.text).clicked() { ui.close(); *dialog = Dialog::Place { at: String::new(), label: String::new(), thread }; }
                });
                if ready {
                    let (rect, send) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                    send.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Send")));
                    ui.painter().circle_filled(rect.center(), 16.0, if send.hovered() || send.has_focus() { p.accent.gamma_multiply(0.85) } else { p.accent });
                    icon::paint(ui.painter(), icon::within(rect, 18.0).translate(vec2(1.0, 0.0)), Icon::Send, p.on_accent);
                    if send.on_hover_text(t("Send")).clicked() || enter {
                        let new = c.editing.is_none();
                        let before = out.len();
                        page = c.send(state, thread, out);
                        if new && state.settings.view.newest_after_sending && out[before..].iter().any(|o| matches!(o, Command::Send { .. } | Command::Compose { .. })) {
                            let now = ui.input(|i| i.time);
                            ui.data_mut(|d| { d.insert_temp(egui::Id::unique(("down", thread)), true); d.insert_temp(egui::Id::unique(("sent", thread)), now); });
                            // Among older messages it wouldn't show up.
                            if !thread && state.timeline.focus.is_some() { out.push(Command::OpenRoom(state.timeline.room.clone())); }
                        }
                    }
                }
                let now = ui.min_rect().right() - edit.response.rect.left() - width;
                if (now - tail).abs() > 0.5 { ui.data_mut(|d| d.insert_temp(tail_id, now)); ui.ctx().request_repaint(); }
                let typing = !c.text.trim().is_empty() && !c.text.starts_with('/');
                if !thread && typing != c.typing { c.typing = typing; out.push(Command::Typing(typing)); }
            });
        });
        match page {
            Some(slash::Page::Picture(face)) => {
                use crate::backend::{account, rooms};
                let room = state.timeline.room.clone();
                picker::ask(ui.ctx(), picker::Kind::Picture, move |mut paths| {
                    let path = paths.pop()?;
                    Some(picker::Choice::Do(match face {
                        slash::Face::Mine => Command::Account(account::Action::SetPicture(Some(path))),
                        slash::Face::MineHere => Command::Room { room, action: rooms::Action::OwnPicture(path) },
                        slash::Face::Room => Command::Room { room, action: rooms::Action::SetPicture(Some(path)) },
                    }))
                });
            }
            Some(slash::Page::Help) => self.dialog = Dialog::Help,
            Some(slash::Page::Tools) => self.dialog = Dialog::tools(),
            Some(slash::Page::Person(id)) => self.dialog = Dialog::Person(id),
            Some(slash::Page::Widgets) => self.open_room_settings(state, room::Tab::Widgets, out),
            None => {}
        }
    }
}

/// Lays out text that has parts running from right to left, and tells which character each one drawn stands for.
fn turned_text(ui: &Ui, text: &str, width: f32, color: Color32) -> (std::sync::Arc<egui::Galley>, Vec<(usize, bool)>) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let wide = |word: &str| ui.fonts_mut(|f| f.layout_no_wrap(word.to_owned(), font.clone(), color).size().x);
    let space = wide("x x") - wide("xx");
    let (mut lines, mut start, mut used, mut at) = (Vec::new(), 0, 0.0, 0);
    for word in text.split_inclusive(char::is_whitespace) {
        let size = wide(word.trim_end()) + space;
        if used + size > width && at > start { lines.push(start..at); start = at; used = 0.0; }
        used += size;
        at += word.len();
        if word.ends_with('\n') { lines.push(start..at); start = at; used = 0.0; }
    }
    lines.push(start..text.len());
    let (drawn, map) = bidi::editable(text, &lines);
    let mut job = LayoutJob::simple(drawn, font.clone(), color, f32::INFINITY);
    job.wrap.max_width = width.max(1.0) * 2.0;
    (ui.fonts_mut(|f| f.layout_job(job)), map)
}

fn recording(ui: &mut Ui, now: &Recording, c: &mut Composer, thread: bool, out: &mut Vec<Command>) {
    let p = palette(ui.ctx());
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    ui.horizontal(|ui| {
        let passed = (now.levels.len() / 10) as u64;
        ui.add_space(8.0);
        ui.colored_label(p.alert, "●");
        ui.label(format!("{}:{:02}", passed / 60, passed % 60));
        let (rect, _) = ui.allocate_exact_size(vec2((ui.available_width() - 96.0).max(40.0), 28.0), Sense::hover());
        let bars = (rect.width() / 5.0) as usize;
        for (i, level) in now.levels.iter().rev().take(bars).enumerate() {
            ui.painter().rect_filled(Rect::from_center_size(rect.right_center() - vec2(i as f32 * 5.0 + 2.0, 0.0), vec2(3.0, rect.height() * level.clamp(0.08, 1.0))), 1, p.accent);
        }
        let mut done = |send: bool| { c.history = None; let reply_to = c.reply.take().filter(|_| send).map(|r| r.0); out.push(Command::FinishRecording { send, reply_to, thread }); };
        if icon_button(ui, Icon::Trash, t("Discard"), 36.0).clicked() { done(false); }
        let (rect, send) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
        send.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Send")));
        ui.painter().circle_filled(rect.center(), 16.0, p.accent);
        icon::paint(ui.painter(), icon::within(rect, 18.0).translate(vec2(1.0, 0.0)), Icon::Send, p.on_accent);
        if send.on_hover_text(t("Send")).clicked() { done(true); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_follow_the_cursor() {
        assert_eq!(piece("hi @ad there", 6), Some((3, "@ad")));
        assert_eq!(piece("/ki", 3), Some((0, "/ki")));
        assert_eq!((piece("a /ki", 5), piece("at 10:30", 8), piece("mail a@b", 8), piece("日本 :ta", 10)), (None, None, None, Some((7, ":ta"))));
        let state = State { members: vec![MemberRow { user_id: "@ada:x".into(), name: "Ada Byron".into(), ..MemberRow::default() }], ..State::default() };
        assert_eq!(offers(&state, "@byr")[0].person.as_deref(), Some("@ada:x"));
        assert_eq!(offers(&state, "@ro")[0].show, "@room");
    }

    #[test]
    fn picked_names_become_links() {
        let people = [("Ada".to_owned(), "@ada:x".to_owned()), ("Ada B".to_owned(), "@b:x".to_owned())];
        assert_eq!(linked("Ada B, Adam and Ada", &people), "[Ada B](https://matrix.to/#/@b:x), Adam and [Ada](https://matrix.to/#/@ada:x)");
    }

    #[test]
    fn typed_faces_become_emoji() { assert_eq!(emojify("ok :) :tada: at 10:30: x:)"), "ok 🙂 🎉 at 10:30: x:)"); }
}
