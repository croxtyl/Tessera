//! Formatted messages. Only known tags have an effect; anything else is shown
//! as its text, so a message can't bring in scripts, styles or remote content.
use super::{bidi, t, theme::Palette};
use crate::links::safe;
use egui::{Align, Frame, Label, Layout, Margin, RichText, Sense, Ui};
use std::{cell::RefCell, collections::HashMap, ops::Range, rc::Rc};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span { pub text: String, pub bold: bool, pub italic: bool, pub code: bool, pub strike: bool, pub hidden: bool, pub color: Option<egui::Color32>, pub link: Option<String>, /** A small picture that stands for the text, as custom emoji have. */ pub image: Option<String>, /** A formula, and whether it has a line of its own. */ pub maths: Option<(String, bool)> }

#[derive(Clone, Debug, PartialEq)]
pub enum Block { Text { spans: Vec<Span>, quote: bool, depth: usize, marker: Option<String>, heading: bool }, Code(String) }

#[derive(Default)]
struct Builder { blocks: Vec<Block>, spans: Vec<Span>, quote: usize, lists: Vec<Option<usize>>, marker: Option<String>, heading: bool, count: usize }

/// More pieces than this aren't told apart any more. No honest message has so many, and each has to be drawn.
const MOST: usize = 1_500;

impl Builder {
    fn push(&mut self, span: Span) {
        self.count += 1;
        match self.spans.last_mut() { Some(last) if self.count > MOST => last.text.push_str(&span.text), _ => self.spans.push(span) }
    }

    fn flush(&mut self) {
        let mut spans = std::mem::take(&mut self.spans);
        if let Some(last) = spans.last_mut() { last.text.truncate(last.text.trim_end().len()); }
        if spans.iter().all(|s| s.text.trim().is_empty()) { return; }
        // Each block costs about as much as a piece.
        self.count += 1;
        if self.count > MOST && let Some(Block::Text { spans: last, .. }) = self.blocks.last_mut() && let Some(last) = last.last_mut() {
            for span in spans { last.text.push('\n'); last.text.push_str(&span.text); }
            self.marker = None;
            return;
        }
        self.blocks.push(Block::Text { spans, quote: self.quote > 0, depth: self.lists.len().min(8), marker: self.marker.take(), heading: self.heading });
    }
}

pub fn html(source: &str) -> Vec<Block> {
    let mut b = Builder::default();
    let mut style = Span::default();
    let mut links: Vec<Option<String>> = Vec::new();
    let mut marks = Vec::new();
    // Whether each open box is a formula, whose contents only repeat it for others.
    let mut boxes = Vec::new();
    let (mut pre, mut skip) = (None::<String>, 0usize);
    let mut rest = source;
    // Behind the last '>' there are no tags, so nothing has to be searched there again and again.
    let last = source.rfind('>').unwrap_or(0);
    while !rest.is_empty() {
        let named = rest.starts_with('<') && source.len() - rest.len() < last && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!');
        let tag = if named { rest.find('>') } else { None };
        let Some(end) = tag else {
            // Past the first character, which may be a lone '<' or several bytes long.
            let first = rest.chars().next().map_or(0, char::len_utf8);
            let end = rest[first..].find('<').map_or(rest.len(), |i| i + first);
            let text = unescape(&rest[..end]);
            rest = &rest[end..];
            if skip > 0 { continue; }
            if let Some(code) = &mut pre { code.push_str(&text); continue; }
            let mut text = collapse(&text);
            if b.spans.last().is_none_or(|s| s.text.ends_with([' ', '\n'])) { text = text.trim_start().to_owned(); }
            if !text.is_empty() { b.push(Span { text, link: links.last().cloned().flatten(), ..style.clone() }); }
            continue;
        };
        let inner = &rest[1..end];
        rest = &rest[end + 1..];
        let (closing, inner) = inner.strip_prefix('/').map_or((false, inner), |i| (true, i));
        let name = inner.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or_default().to_ascii_lowercase();
        match name.as_str() {
            "mx-reply" | "script" | "style" => skip = if closing { skip.saturating_sub(1) } else { skip + 1 },
            "b" | "strong" => style.bold = !closing,
            "i" | "em" => style.italic = !closing,
            "s" | "del" | "strike" => style.strike = !closing,
            "code" if pre.is_none() => style.code = !closing,
            "a" => if closing { links.pop(); } else { links.push(attribute(inner, "href").filter(|h| safe(h))); },
            "span" | "font" => if closing { if let Some((hidden, color, maths)) = marks.pop() { (style.hidden, style.color) = (hidden, color); if maths { skip = skip.saturating_sub(1); } } } else {
                let maths = if skip == 0 { attribute(inner, "data-mx-maths") } else { None };
                marks.push((style.hidden, style.color, maths.is_some()));
                if let Some(tex) = maths { b.push(Span { text: tex.clone(), code: true, maths: Some((tex, false)), ..style.clone() }); skip += 1; }
                // Written without a value, or with the reason as one.
                style.hidden |= inner.to_ascii_lowercase().contains("data-mx-spoiler");
                style.color = attribute(inner, "data-mx-color").or_else(|| attribute(inner, "color")).and_then(|c| egui::Color32::from_hex(&c).ok()).or(style.color);
            },
            "br" => match &mut pre { Some(code) => code.push('\n'), None => if let Some(s) = b.spans.last_mut() { s.text.push('\n') } },
            "pre" => if closing { if let Some(code) = pre.take() { b.blocks.push(Block::Code(code.trim_end().to_owned())); } } else { b.flush(); pre = Some(String::new()); },
            "div" if closing => { if boxes.pop() == Some(true) { skip = skip.saturating_sub(1); } b.flush(); }
            "div" => {
                b.flush();
                let maths = if skip == 0 { attribute(inner, "data-mx-maths") } else { None };
                boxes.push(maths.is_some());
                if let Some(tex) = maths { b.push(Span { text: tex.clone(), code: true, maths: Some((tex, true)), ..style.clone() }); b.flush(); skip += 1; }
            }
            "p" | "tr" | "table" => b.flush(),
            "td" | "th" if closing => if let Some(s) = b.spans.last_mut() { s.text.push_str("  "); },
            "blockquote" => { b.flush(); b.quote = if closing { b.quote.saturating_sub(1) } else { b.quote + 1 }; }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => { b.flush(); b.heading = !closing; }
            "ul" | "ol" => { b.flush(); if closing { b.lists.pop(); } else { b.lists.push((name == "ol").then(|| attribute(inner, "start").and_then(|s| s.parse().ok()).unwrap_or(1))); } }
            "li" => { b.flush(); if !closing { b.marker = Some(match b.lists.last_mut() { Some(Some(n)) => { *n += 1; format!("{}.", *n - 1) } _ => "•".into() }); } }
            "img" => if skip == 0 && let Some(alt) = attribute(inner, "alt").or_else(|| attribute(inner, "title")) {
                // Only pictures that the user's own server hands out, and only in the size of a letter.
                let image = attribute(inner, "src").filter(|s| s.starts_with("mxc://"));
                b.push(Span { text: alt, image, ..style.clone() });
            },
            _ => {}
        }
    }
    if let Some(code) = pre { b.blocks.push(Block::Code(code)); }
    b.flush();
    b.blocks
}

/// Unformatted text, where only web addresses become links.
pub fn plain(source: &str) -> Vec<Block> {
    let mut spans: Vec<Span> = Vec::new();
    for word in source.split_inclusive(char::is_whitespace) {
        let bare = word.trim_end().trim_end_matches(['.', ',', ')', '!', '?', ';', ':']);
        if safe(bare) && bare.contains("://") {
            spans.push(Span { text: bare.into(), link: Some(bare.into()), ..Span::default() });
            spans.push(Span { text: word[bare.len()..].into(), ..Span::default() });
        } else if let Some(last) = spans.last_mut().filter(|s| s.link.is_none()) { last.text.push_str(word); }
        else { spans.push(Span { text: word.into(), ..Span::default() }); }
    }
    vec![Block::Text { spans, quote: false, depth: 0, marker: None, heading: false }]
}

/// The value of an attribute, read in one go from left to right.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag.trim_start_matches(|c: char| !c.is_whitespace()).trim_start();
    while !rest.is_empty() {
        let end = rest.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(rest.len());
        let (key, after) = rest.split_at(end);
        let Some(value) = after.trim_start().strip_prefix('=').map(str::trim_start) else {
            // An attribute without a value. A lone '=' can't get here.
            rest = after.trim_start();
            continue;
        };
        let (value, after) = match value.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            Some(quote) => value[1..].split_once(quote).unwrap_or((&value[1..], "")),
            None => value.split_at(value.find(char::is_whitespace).unwrap_or(value.len())),
        };
        if key.eq_ignore_ascii_case(name) { return Some(unescape(value)); }
        rest = after.trim_start();
    }
    None
}

thread_local! { static PARSED: RefCell<HashMap<u64, Rc<Vec<Block>>>> = RefCell::default(); }

/// A message's text, ready to draw. Remembered, as the same ones are drawn many times.
pub fn parsed(plain_text: &str, formatted: Option<&str>) -> Rc<Vec<Block>> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (plain_text, formatted).hash(&mut hasher);
    let key = hasher.finish();
    PARSED.with_borrow_mut(|kept| {
        if let Some(found) = kept.get(&key) { return found.clone(); }
        if kept.len() > 600 { kept.clear(); }
        let blocks = Rc::new(formatted.map(html).filter(|b| !b.is_empty()).unwrap_or_else(|| plain(plain_text)));
        kept.insert(key, blocks.clone());
        blocks
    })
}

/// Words that most programming languages give a meaning.
const WORDS: [&str; 62] = ["abstract", "and", "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "def", "default", "do", "elif", "else", "enum", "export", "extends", "false", "finally", "fn", "for", "from", "func", "function", "if", "impl", "import", "in", "interface", "let", "match", "mod", "mut", "new", "nil", "none", "not", "null", "or", "package", "pass", "private", "protected", "pub", "public", "return", "self", "static", "struct", "super", "switch", "this", "throw", "trait", "true", "try", "type", "use", "var", "while"];

/// Colours comments, strings, numbers and common words, without knowing the language.
fn coloured(code: &str, p: Palette, font: egui::FontId) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};
    let mut job = LayoutJob::default();
    let format = |color| TextFormat { font_id: font.clone(), color, ..TextFormat::default() };
    if code.len() > 20_000 { job.append(code, 0.0, format(p.text)); return job; }
    let mut rest = code;
    while let Some(first) = rest.chars().next() {
        let line = || rest.find('\n').unwrap_or(rest.len());
        let start = job.text.is_empty() || job.text.ends_with(char::is_whitespace);
        let (end, color) = if rest.starts_with("//") || (start && (rest.starts_with("# ") || rest.starts_with("-- "))) { (line(), p.muted) }
            else if rest.starts_with("/*") { (rest.find("*/").map_or(rest.len(), |i| i + 2), p.muted) }
            else if matches!(first, '"' | '\'' | '`') {
                let mut escaped = false;
                let end = rest.char_indices().skip(1).find(|(_, c)| { let done = !escaped && (*c == first || *c == '\n'); escaped = !escaped && *c == '\\'; done });
                // An apostrophe on its own, as in "don't" or a lifetime.
                match end { Some((i, c)) if c == first => (i + 1, p.link), _ => (1, p.text) }
            }
            else if first.is_alphanumeric() || first == '_' {
                let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
                (end, if first.is_ascii_digit() { p.link } else if WORDS.contains(&rest[..end].to_ascii_lowercase().as_str()) { p.accent } else { p.text })
            }
            else { (rest.find(|c: char| c.is_alphanumeric() || matches!(c, '_' | '"' | '\'' | '`' | '/' | '#' | '-')).filter(|i| *i > 0).unwrap_or(first.len_utf8()), p.text) };
        job.append(&rest[..end], 0.0, format(color));
        rest = &rest[end..];
    }
    job
}

fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() { if !c.is_whitespace() || c == '\u{a0}' { out.push(c); } else if !out.ends_with(' ') { out.push(' '); } }
    out
}

fn unescape(text: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let decoded = rest.bytes().take(11).position(|b| b == b';').and_then(|end| {
            let c = match &rest[1..end] {
                "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'', "nbsp" => '\u{a0}',
                code => char::from_u32(match code.strip_prefix('#')? { n if n.starts_with(['x', 'X']) => u32::from_str_radix(&n[1..], 16).ok()?, n => n.parse().ok()? })?,
            };
            Some((c, end + 1))
        });
        match decoded { Some((c, len)) => { out.push(c); rest = &rest[len..]; } None => { out.push('&'); rest = &rest[1..]; } }
    }
    out + rest
}

fn styled(s: &Span, text: &str, p: Palette, base: egui::Color32, heading: bool, italic: bool, dark: bool) -> RichText {
    // Colours that would vanish into the background are left out.
    let readable = |c: egui::Color32| { let light = c.r() as u32 * 3 + c.g() as u32 * 6 + c.b() as u32; if dark { light > 900 } else { light < 1500 } };
    let color = if s.link.is_some() { p.link } else { s.color.filter(|c| readable(*c)).unwrap_or(base) };
    let mut text = RichText::new(text).color(color);
    if s.bold || heading { text = text.family(super::theme::bold_family()); }
    if heading { text = text.size(17.0); }
    if s.italic || italic { text = text.italics(); }
    if s.strike { text = text.strikethrough(); }
    if s.code { text = text.monospace().background_color(p.raised); }
    text
}

/// Where the frame is kept in which a link opened its own menu.
pub fn own_menu() -> egui::Id { egui::Id::unique("link-menu") }

/// Draws a piece of text. Returns the link if it was clicked.
fn piece(ui: &mut Ui, s: &Span, text: &str, look: impl Fn(&str) -> RichText, line: bool, p: Palette) -> Option<String> {
    let id = ui.scope_id().with(("spoiler", &s.text));
    if s.hidden && !ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
        let cover = ui.add(Label::new(look(&"█".repeat(text.chars().count().min(24))).color(p.muted)).sense(Sense::click())).on_hover_text(t("Hidden. Click to show.")).on_hover_cursor(egui::CursorIcon::PointingHand);
        cover.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Hidden. Click to show.")));
        if cover.clicked() { ui.data_mut(|d| d.insert_temp(id, true)); }
        return None;
    }
    match &s.link {
        Some(url) => {
            let link = ui.add(Label::new(look(text).underline()).sense(Sense::click())).on_hover_text(url).on_hover_cursor(egui::CursorIcon::PointingHand);
            link.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, text));
            if link.secondary_clicked() { let now = ui.ctx().cumulative_frame_nr(); ui.data_mut(|d| d.insert_temp(own_menu(), now)); }
            link.context_menu(|ui| if ui.button(t("Copy link")).clicked() { ui.ctx().copy_text(url.clone()); ui.close(); });
            link.clicked().then(|| url.clone())
        }
        None => { let label = Label::new(look(text)).selectable(true); ui.add(if line { label.extend() } else { label.wrap() }); None }
    }
}

fn wide(ui: &Ui, text: RichText) -> f32 { egui::WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body).size().x }

/// How much room these spaces take, measured between two letters.
fn gap(ui: &Ui, span: &Span, spaces: &str, look: &dyn Fn(&Span, &str) -> RichText) -> f32 {
    let spaces = spaces.trim_matches('\n');
    if spaces.is_empty() { 0.0 } else { wide(ui, look(span, &format!("x{spaces}x"))) - wide(ui, look(span, "xx")) }
}

/// Lines of a paragraph that has text running from right to left, as ranges
/// in it. Wrapping happens in reading order, before anything is reordered.
fn lines(ui: &Ui, whole: &str, spans: &[Span], width: f32, look: &dyn Fn(&Span, &str) -> RichText) -> Vec<Range<usize>> {
    let (mut out, mut start, mut used, mut at) = (Vec::new(), 0, 0.0, 0);
    for span in spans {
        for word in span.text.split_inclusive(char::is_whitespace) {
            let wide = wide(ui, look(span, word.trim_end())) + gap(ui, span, &word[word.trim_end().len()..], look);
            if used + wide > width && at > start { out.push(start..at); start = at; used = 0.0; }
            used += wide;
            at += word.len();
            if word.ends_with('\n') { out.push(start..at); start = at; used = 0.0; }
        }
    }
    if start < whole.len() { out.push(start..whole.len()); }
    out
}

/// Lines of code that are shown before the rest has to be asked for.
const LINES: usize = 12;

/// A block of code, with the numbers of its lines and buttons to copy and open all of it.
fn listing(ui: &mut Ui, code: &str, p: Palette, view: &crate::settings::View) {
    let count = code.lines().count();
    let id = ui.scope_id().with("whole");
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(view.long_code);
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let shown = if open || count <= LINES { code } else { let end = code.match_indices('\n').nth(LINES - 1).map_or(code.len(), |m| m.0); &code[..end] };
    let frame = Frame::new().fill(p.hover).stroke(egui::Stroke::new(1.0, p.line)).corner_radius(4).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        if view.code_lines && count > 1 {
            let room = ui.fonts_mut(|f| f.layout_no_wrap(count.to_string(), font.clone(), p.muted).size().x);
            // Placed next to each line once that is known, as long ones take several rows.
            let (numbers, _) = ui.allocate_exact_size(egui::vec2(room, 0.0), Sense::hover());
            let text = ui.add(Label::new(coloured(shown, p, font.clone())).wrap());
            let galley = ui.fonts_mut(|f| { let mut job = coloured(shown, p, font.clone()); job.wrap.max_width = text.rect.width() + 0.5; f.layout_job(job) });
            let (mut line, mut fresh) = (1, true);
            for row in &galley.rows {
                if fresh { ui.painter().text(egui::pos2(numbers.right(), text.rect.top() + row.pos.y), egui::Align2::RIGHT_TOP, line, font.clone(), p.muted); line += 1; }
                fresh = row.ends_with_newline;
            }
        } else { ui.add(Label::new(coloured(shown, p, font)).wrap()); }
    })).response;
    ui.horizontal(|ui| {
        if count > LINES && ui.small_button(if open { t("Show less") } else { t("Show all lines") }).clicked() { open = !open; ui.data_mut(|d| d.insert_temp(id, open)); }
        if ui.rect_contains_pointer(frame.rect.expand2(egui::vec2(0.0, 34.0))) || count > LINES { if ui.small_button(t("Copy code")).clicked() { ui.ctx().copy_text(code.to_owned()); } }
        // Its place is kept, so that nothing jumps under the pointer.
        else { ui.allocate_space(egui::vec2(1.0, 28.0)); }
    });
}

/// Whether there is nothing but a few emoji, which are shown large then.
pub fn only_emoji(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() || text.len() > 200 { return false; }
    let mut count = 0;
    words.iter().all(|word| { let mut rest = *word; while !rest.is_empty() { let Some(end) = (1..=rest.len().min(48)).rev().filter(|i| rest.is_char_boundary(*i)).find(|i| emojis::get(&rest[..*i]).is_some()) else { return false }; rest = &rest[end..]; count += 1; } true }) && count <= 12
}

/// Draws the blocks. Returns a link that was clicked.
pub(super) fn show(ui: &mut Ui, blocks: &[Block], p: Palette, muted: bool, italic: bool, pics: &mut super::Pictures) -> Option<String> {
    let color = if muted { p.muted } else { p.text };
    let dark = ui.visuals().dark_mode;
    let mut clicked = None;
    for (n, block) in blocks.iter().enumerate() {
        match block {
            Block::Code(code) => { ui.push_id(n, |ui| listing(ui, code, p, &pics.state.settings.view)); }
            Block::Text { spans, quote, depth, marker, heading } => {
                let base = if *quote { p.muted } else { color };
                let look = |s: &Span, text: &str| styled(s, text, p, base, *heading, italic, dark);
                let indent = if *quote { 12.0 } else { 0.0 } + depth.saturating_sub(1) as f32 * 16.0;
                let whole: String = spans.iter().map(|s| s.text.as_str()).collect();
                let response = if bidi::needed(&whole) {
                    let from_right = bidi::from_right(&whole);
                    ui.push_id(n, |ui| ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                        let width = ui.available_width();
                        for (i, line) in lines(ui, &whole, spans, width - indent - 24.0, &look).into_iter().enumerate() {
                            let text = whole[line.clone()].trim_end();
                            let layout = if from_right { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
                            ui.allocate_ui_with_layout(egui::vec2(width, 0.0), layout, |ui| {
                                ui.add_space(indent);
                                if let Some(m) = marker.as_ref().filter(|_| i == 0) { ui.label(RichText::new(format!("{m}  ")).color(p.muted)); }
                                let mut pieces = bidi::order(text, from_right);
                                if from_right { pieces.reverse(); }
                                for part in pieces {
                                    let mut from = 0;
                                    let mut cuts: Vec<(&Span, Range<usize>)> = spans.iter().filter_map(|s| {
                                        let range = from..from + s.text.len();
                                        from = range.end;
                                        let cut = range.start.max(line.start + part.range.start)..range.end.min(line.start + part.range.end);
                                        (cut.start < cut.end).then_some((s, cut))
                                    }).collect();
                                    // A piece that reads towards the edge it starts from keeps the order of its spans.
                                    if part.back != from_right { cuts.reverse(); }
                                    for (s, cut) in cuts {
                                        // Labels drop spaces at their ends, so those are left free instead.
                                        let words = whole[cut.clone()].trim();
                                        let start = cut.start + whole[cut.clone()].find(words).unwrap_or(0);
                                        let gaps = (gap(ui, s, &whole[cut.start..start], &look), gap(ui, s, &whole[start + words.len()..cut.end], &look));
                                        let (first, last) = if part.back == from_right { gaps } else { (gaps.1, gaps.0) };
                                        ui.add_space(first);
                                        if !words.is_empty() { ui.push_id(cut.start, |ui| if let Some(link) = piece(ui, s, &bidi::mirrored(words, part.back), |text| look(s, text), true, p) { clicked = Some(link); }); }
                                        ui.add_space(last);
                                    }
                                }
                            });
                        }
                    }).response).inner
                } else { ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(indent);
                    if let Some(m) = marker { ui.label(RichText::new(format!("{m}  ")).color(p.muted)); }
                    for s in spans {
                        if let Some(texture) = s.image.as_deref().filter(|_| !s.hidden).and_then(|source| pics.get(ui.ctx(), source, 64)) {
                            ui.add(egui::Image::new(&texture).fit_to_exact_size(egui::vec2(22.0, 22.0)).alt_text(&s.text)).on_hover_text(&s.text);
                            continue;
                        }
                        if let Some((tex, alone)) = s.maths.as_ref().filter(|_| !s.hidden && pics.state.settings.view.maths) { super::maths::show(ui, tex, *alone, base); continue; }
                        if let Some(link) = piece(ui, s, &s.text, |text| look(s, text), false, p) { clicked = Some(link); }
                    }
                }).response };
                if *quote { ui.painter().vline(response.rect.left() + 3.0, response.rect.y_range(), egui::Stroke::new(2.0, p.border)); }
            }
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(blocks: &[Block]) -> String {
        blocks.iter().map(|b| match b { Block::Code(c) => format!("[{c}]"), Block::Text { spans, marker, .. } => format!("{}{}", marker.as_ref().map(|m| format!("{m} ")).unwrap_or_default(), spans.iter().map(|s| s.text.as_str()).collect::<String>()) }).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn structure_is_kept() {
        assert_eq!(text(&html("<p>One <b>two</b></p>\n<ol><li>a</li><li>b</li></ol><pre><code>x &lt; y\n  z</code></pre>")), "One two|1. a|2. b|[x < y\n  z]");
        let Block::Text { spans, .. } = &html("plain <strong>bold <em>both</em></strong>")[0] else { panic!() };
        assert!(!spans[0].bold && spans[1].bold && spans[2].bold && spans[2].italic);
    }

    #[test]
    fn hostile_markup_is_harmless() {
        assert_eq!(text(&html("<script>alert(1)</script>ok<mx-reply>old</mx-reply>")), "ok");
        for bad in ["javascript:alert(1)", "file:///etc/passwd", "data:text/html,x"] {
            let Block::Text { spans, .. } = &html(&format!("<a href=\"{bad}\">x</a>"))[0] else { panic!() };
            assert_eq!(spans[0].link, None, "{bad}");
        }
        for odd in ["<", "a < b", "<é>", "&", "&#xffffffff;", "<a href=", "é<b", "<>", "</"] { html(odd); plain(odd); }
        assert_eq!(text(&html("a < b &amp; c")), "a < b & c");
        assert_eq!(text(&html("a <b>b</b> < c <unclosed &é; &ampersand;")), "a b < c <unclosed &é; &ampersand;");
        assert_eq!(text(&html("<p>été</p><p>日本</p>")), "été|日本");
    }

    #[test]
    fn long_hostile_markup_takes_no_time() {
        let size = 60_000;
        let fill = |piece: &str| piece.repeat(size / piece.len());
        for text in [fill("<a "), fill("&"), fill("<b>"), fill("<i>x</i>"), fill("<li>x"), fill("<ul>"), fill("<blockquote>x"), format!("<a {}>x</a>", fill("href ")), format!("<a {}>x</a>", fill("=")), format!("<a {}>x</a>", fill("x='")), fill("&#x"), fill("<font color=red>x")] {
            let begun = std::time::Instant::now();
            let blocks = html(&text);
            assert!(begun.elapsed().as_millis() < 400, "{} took {:?}", &text[..20], begun.elapsed());
            let pieces: usize = blocks.iter().map(|b| match b { Block::Text { spans, .. } => spans.len(), Block::Code(_) => 1 }).sum();
            assert!(pieces <= MOST + 1 && blocks.len() <= MOST + 1, "{} gives {pieces} pieces", &text[..20]);
        }
    }

    #[test]
    fn attributes_are_read_one_by_one() {
        let tag = "a title=\"href='no'\" data-href=no HREF = 'https://e.org/?a&amp;b' checked alt=x";
        assert_eq!(attribute(tag, "href").as_deref(), Some("https://e.org/?a&b"));
        assert_eq!((attribute(tag, "alt").as_deref(), attribute(tag, "checked"), attribute(tag, "none")), (Some("x"), None, None));
    }

    #[test]
    fn custom_emoji_come_from_the_server_only() {
        let Block::Text { spans, .. } = &html("<img data-mx-emoticon src=\"mxc://x/y\" alt=\":cat:\"><img src=\"https://track.er/x.png\" alt=\"dog\">")[0] else { panic!() };
        assert!(spans[0].image.as_deref() == Some("mxc://x/y") && spans[0].text == ":cat:" && spans[1].image.is_none() && spans[1].text == "dog");
    }

    #[test]
    fn formulas_replace_their_plain_form() {
        let blocks = html("so <span data-mx-maths=\"a&lt;b\"><code>a&lt;b</code></span> it is<div data-mx-maths=\"x^2\"><code>x^2</code></div>end");
        assert_eq!(text(&blocks), "so a<b it is|x^2|end");
        let Block::Text { spans, .. } = &blocks[1] else { panic!() };
        assert_eq!(spans[0].maths, Some(("x^2".into(), true)));
    }

    #[test]
    fn emoji_on_their_own_are_found() {
        assert!(only_emoji("🎉") && only_emoji("👍🏽 ❤️👨‍👩‍👧") && !only_emoji("ok 👍") && !only_emoji("12") && !only_emoji(""));
    }

    #[test]
    fn code_keeps_every_letter() {
        for code in ["let x = \"a\\\"b\"; // don't", "it's /* open", "# note\nprint('ż')", "'", "a-b -- c\n", "/", "é/é#"] {
            let job = coloured(code, super::super::theme::DARK, egui::FontId::monospace(12.0));
            assert_eq!(job.text, code);
        }
    }

    #[test]
    fn spoilers_and_colours_end_with_their_tag() {
        let Block::Text { spans, .. } = &html("a <span data-mx-spoiler=\"plot\">b <font color=\"#ff0000\">c</font></span> <span data-mx-color=\"#00ff00\">d</span> e")[0] else { panic!() };
        let of = |text: &str| spans.iter().find(|s| s.text.trim() == text).unwrap();
        assert!(!of("a").hidden && of("b").hidden && of("c").hidden && !of("d").hidden && !of("e").hidden);
        assert_eq!((of("c").color, of("d").color, of("e").color), (Some(egui::Color32::RED), Some(egui::Color32::GREEN), None));
    }

    #[test]
    fn addresses_become_links() {
        let Block::Text { spans, .. } = &plain("see https://example.org/a. ok")[0] else { panic!() };
        assert_eq!(spans[1].link.as_deref(), Some("https://example.org/a"));
        assert_eq!(spans.iter().map(|s| s.text.as_str()).collect::<String>(), "see https://example.org/a. ok");
    }
}
