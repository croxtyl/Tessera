//! Tessera's look: the calm surfaces and shapes that users of Element know, with orange as the accent.
use egui::{Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle, Theme, UiKind, Visuals, class::HasClasses, theme::{DefaultStyle, StyleProvider}, widget_style::{ButtonStyle, StyleArgs, TextEditStyle}};
use std::sync::{Arc, OnceLock, RwLock};

#[derive(Clone, Copy)]
pub struct Palette {
    pub rail: Color32, pub side: Color32, pub page: Color32, /** Chosen rows, and what buttons get when the pointer is there. */ pub raised: Color32, pub hover: Color32, pub line: Color32, pub border: Color32, /** Around what can be typed into or ticked. */ pub field: Color32,
    pub text: Color32, pub muted: Color32, /** For what matters even less than muted text. */ pub faint: Color32, pub link: Color32, pub accent: Color32, pub on_accent: Color32, /** Behind things that are chosen or concern the user. */ pub tint: Color32,
    pub alert: Color32, pub on_alert: Color32, /** Behind warnings. */ pub alarm: Color32, pub good: Color32, /** Behind hints, whose text has the colour of links. */ pub hint: Color32,
}

const fn c(hex: u32) -> Color32 { Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8) }

/// The colours of Compound, the design system of Element. Only what is green there is orange here.
pub const DARK: Palette = Palette {
    rail: c(0x101317), side: c(0x101317), page: c(0x101317), raised: c(0x26282d), hover: c(0x1d1f24), line: c(0x26282d), border: c(0x3c3f44), field: c(0x656c76),
    text: c(0xebeef2), muted: c(0x808994), faint: c(0x656c76), link: c(0x7aacf4), accent: c(0xf6913d), on_accent: c(0x101317), tint: c(0x33190a),
    alert: c(0xfd3e3c), on_alert: c(0x101317), alarm: c(0x3e0000), good: c(0xf6913d), hint: c(0x001e6f),
};
pub const LIGHT: Palette = Palette {
    rail: c(0xffffff), side: c(0xffffff), page: c(0xffffff), raised: c(0xe1e6ec), hover: c(0xf0f2f5), line: c(0xe1e6ec), border: c(0xbdc4cc), field: c(0x818a95),
    text: c(0x1b1d22), muted: c(0x656d77), faint: c(0x818a95), link: c(0x064ab1), accent: c(0xc94f00), on_accent: c(0xffffff), tint: c(0xffefe4),
    alert: c(0xd51928), on_alert: c(0xffffff), alarm: c(0xfff7f6), good: c(0xc94f00), hint: c(0xd8e7fe),
};
/// Backgrounds of avatars without a picture and the letter on them. The letter's colour is that of the name, too.
const TILES: [[(Color32, Color32); 6]; 2] = [
    [(c(0xe0f8d9), c(0x005f00)), (c(0xe3f5f8), c(0x00548c)), (c(0xfaeefb), c(0x822198)), (c(0xf1efff), c(0x5d26cd)), (c(0xffecf0), c(0x9f0850)), (c(0xffefe4), c(0x9b2200))],
    [(c(0x002600), c(0x56c02c)), (c(0x001b4e), c(0x21bacd)), (c(0x37004e), c(0xd991de)), (c(0x22006a), c(0xad9cfe)), (c(0x450018), c(0xfe84a2)), (c(0x470000), c(0xf6913d))],
];

/// The mark: its background and the two colours of its tiles, where these are and how large, as parts of its size.
pub const MARK: [Color32; 3] = [c(0xf26b0f), c(0xffffff), c(0xffd2a6)];
pub const MARK_TILE: f32 = 0.18;
pub const TILES_OF_MARK: [(f32, f32, bool); 5] = [(0.19, 0.19, false), (0.41, 0.19, false), (0.63, 0.19, true), (0.41, 0.41, false), (0.41, 0.63, false)];

/// Colours that the user brought along, and whether they are dark.
static OWN: RwLock<Option<(bool, Palette)>> = RwLock::new(None);

fn colours(dark: bool) -> Palette { match *OWN.read().unwrap() { Some((is, own)) if is == dark => own, _ => if dark { DARK } else { LIGHT } } }

pub fn palette(ctx: &Context) -> Palette { colours(ctx.theme() == Theme::Dark) }

/// Reads a theme in the form that Element takes. What it leaves out stays as it is here.
pub fn read(json: &str) -> Option<(String, bool, Palette)> {
    let theme: serde_json::Value = serde_json::from_str(json).ok()?;
    let dark = theme["is_dark"].as_bool().unwrap_or(false);
    let given = theme["colors"].as_object()?;
    let find = |names: &[&str]| names.iter().find_map(|n| given.get(*n)?.as_str()).and_then(|c| Color32::from_hex(c).ok());
    let mut p = if dark { DARK } else { LIGHT };
    let put = |to: &mut Color32, names: &[&str]| if let Some(color) = find(names) { *to = color; };
    put(&mut p.accent, &["accent-color", "accent"]);
    put(&mut p.link, &["primary-color"]);
    put(&mut p.alert, &["warning-color", "alert"]);
    put(&mut p.rail, &["sidebar-color"]);
    put(&mut p.side, &["roomlist-background-color"]);
    put(&mut p.page, &["timeline-background-color"]);
    put(&mut p.text, &["timeline-text-color"]);
    put(&mut p.muted, &["timeline-text-secondary-color"]);
    put(&mut p.hover, &["timeline-highlights-color"]);
    put(&mut p.border, &["roomlist-separator-color"]);
    put(&mut p.raised, &["roomlist-highlights-color", "timeline-highlights-color"]);
    put(&mut p.line, &["roomlist-separator-color"]);
    p.good = p.accent;
    p.tint = p.page.lerp_to_gamma(p.accent, 0.16);
    p.alarm = p.page.lerp_to_gamma(p.alert, 0.10);
    p.hint = p.page.lerp_to_gamma(p.link, 0.16);
    (p.field, p.faint) = (p.muted, p.muted);
    let light = |c: Color32| u32::from(c.r()) * 3 + u32::from(c.g()) * 6 + u32::from(c.b());
    p.on_accent = if light(p.accent) > 1_400 { c(0x101317) } else { c(0xffffff) };
    Some((theme["name"].as_str().unwrap_or("?").to_owned(), dark, p))
}

/// Element also has one for people who need clearer lines.
pub const CONTRAST: &str = r##"{"name":"High contrast","is_dark":false,"colors":{"accent-color":"#8a3200","primary-color":"#00358c","warning-color":"#9c0012","timeline-text-color":"#000000","timeline-text-secondary-color":"#2b2f36","timeline-highlights-color":"#e4e8ee","roomlist-separator-color":"#5a6069"}}"##;

/// Puts these colours and this font in place. Empty ones bring back what comes along.
pub fn choose(ctx: &Context, colours: &str, font: &str) {
    *OWN.write().unwrap() = read(colours).map(|(_, dark, p)| (dark, p));
    visuals(ctx);
    fonts(ctx, font);
}

fn installed() -> &'static fontdb::Database {
    static FOUND: OnceLock<fontdb::Database> = OnceLock::new();
    FOUND.get_or_init(|| { let mut all = fontdb::Database::new(); all.load_system_fonts(); all })
}

/// The names of all fonts on this computer.
pub fn font_names() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names: Vec<String> = installed().faces().filter_map(|f| f.families.first()).map(|f| f.0.clone()).filter(|n| !n.starts_with('.')).collect();
        names.sort();
        names.dedup();
        names
    })
}

fn font_data(name: &str, weight: fontdb::Weight) -> Option<FontData> {
    let all = installed();
    let id = all.query(&fontdb::Query { families: &[fontdb::Family::Name(name)], weight, ..Default::default() })?;
    all.with_face_data(id, |bytes, index| { let mut data = FontData::from_owned(bytes.to_vec()); data.index = index; data })
}

/// The colours that stand for a person or room: for the background, and for text.
pub fn tile(id: &str, dark: bool) -> (Color32, Color32) {
    // As Element does it, so everyone has the same colour in both.
    let hash: usize = id.encode_utf16().map(usize::from).sum();
    let tiles = &TILES[usize::from(dark)];
    tiles[hash % tiles.len()]
}

/// A button that is a row of a list, and one of the pages of a dialog. With [`ICON`] there is room for an icon in front of the text.
pub const ROW: &str = "tessera-row";
pub const TAB: &str = "tessera-tab";
pub const ICON: &str = "tessera-icon";

/// Buttons are pills, while fields and the rows of menus and lists only have soft corners.
struct Shapes;

impl StyleProvider<TextEditStyle> for Shapes {
    fn style(&mut self, of: &StyleArgs<'_>) -> TextEditStyle {
        let mut style: TextEditStyle = DefaultStyle.style(of);
        style.atom_layout.frame.corner_radius = CornerRadius::same(8);
        style
    }
}

impl StyleProvider<ButtonStyle> for Shapes {
    fn style(&mut self, of: &StyleArgs<'_>) -> ButtonStyle {
        let mut style: ButtonStyle = DefaultStyle.style(of);
        let has = |class: &str| of.classes.has_class(class);
        if has(&egui::Button::CLASS_NO_FRAME) { return style; }
        let p = colours(of.style.visuals.dark_mode);
        let look = &mut style.atom_layout;
        let row = has(ROW) || has(TAB) || of.stack.contained_in(UiKind::Menu);
        look.align2 = Some(if row { egui::Align2::LEFT_CENTER } else { egui::Align2::CENTER_CENTER });
        if has(&egui::Button::CLASS_SELECTED) { look.frame.fill = p.raised; look.text_style.color = p.text; }
        if row {
            look.frame.inner_margin = Margin { left: if has(ICON) { 46 } else { 14 }, right: 14, top: 9, bottom: 9 };
            look.frame.corner_radius = CornerRadius::same(if has(TAB) { 99 } else { 0 });
            look.frame.stroke = Stroke::NONE;
        } else if has(&egui::Button::CLASS_SMALL) {
            look.frame.inner_margin.left -= 5;
            look.frame.inner_margin.right -= 5;
            look.frame.inner_margin.top += 3;
            look.frame.inner_margin.bottom += 3;
            look.text_style.font_id = FontId::new(13.0, bold_family());
        } else { look.text_style.font_id = FontId::new(14.5, bold_family()); }
        style
    }
}

pub fn bold_family() -> FontFamily { FontFamily::Name("bold".into()) }

/// Between the usual text and bold.
pub fn medium_family() -> FontFamily { FontFamily::Name("medium".into()) }

/// The family for a reaction. The text font has a plain heart and a few other signs of its own, so for a real emoji
/// the coloured font goes first. It also has digits, so it isn't for anything else.
pub fn face_family(key: &str) -> FontFamily { if emojis::get(key).is_some() { FontFamily::Name("faces".into()) } else { FontFamily::Proportional } }

/// A font of the system. Only the parts of it that are used get into memory, and other programs share them. It stays
/// until the end, as fonts do, so each file is opened once.
fn mapped(path: &str) -> Option<&'static [u8]> {
    static OPEN: std::sync::Mutex<Vec<(String, &'static [u8])>> = std::sync::Mutex::new(Vec::new());
    let mut open = OPEN.lock().unwrap();
    if let Some(found) = open.iter().find(|f| f.0 == path) { return Some(found.1); }
    // Installing a newer font replaces the file instead of writing into it, so what is mapped doesn't change.
    let map = unsafe { memmap2::Mmap::map(&std::fs::File::open(path).ok()?) }.ok()?;
    let bytes: &'static [u8] = Box::leak(Box::new(map));
    open.push((path.into(), bytes));
    Some(bytes)
}

/// Any installed font that has the letter, as fontconfig tells, for when the system's own choice has none.
pub fn any_font(wanted: &egui::epaint::text::FallbackRequest<'_>) -> Option<egui::epaint::text::FontInsert> {
    static TRIES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    // Asking takes a moment, so text full of unknown letters doesn't get to do it forever.
    if TRIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) > 40 { return None; }
    let letter = wanted.cluster.chars().next()? as u32;
    let found = crate::desktop::program("fc-list").args([&format!(":charset={letter:x}"), "--format=%{file}\t%{index}\n"]).output().ok()?;
    let found = String::from_utf8(found.stdout).ok()?;
    let plain = |l: &&str| l.contains("Regular");
    let (file, index) = found.lines().filter(plain).min().or_else(|| found.lines().min())?.split_once('\t')?;
    let index: u32 = index.parse().ok()?;
    let mut data = FontData::from_static(mapped(file)?);
    data.index = index & 0xffff;
    let families = vec![egui::epaint::text::InsertFontFamily { family: wanted.family.clone(), priority: egui::epaint::text::FontPriority::Lowest }];
    Some(egui::epaint::text::FontInsert::new(&format!("{file}:{index}"), data, families))
}

fn fonts(ctx: &Context, own: &str) {
    let mut fonts = FontDefinitions::default();
    // Inter comes along, so everything looks the same on every system.
    let text = FontData::from_static(include_bytes!("../../assets/InterVariable.ttf"));
    // Bold is a family of its own: the same variable font at a heavier weight.
    let mut heavy = text.clone();
    heavy.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 600.0)]);
    let mut medium = text.clone();
    medium.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 500.0)]);
    let own = (!own.is_empty()).then(|| Some((font_data(own, fontdb::Weight::NORMAL)?, font_data(own, fontdb::Weight::SEMIBOLD)?))).flatten();
    // What a chosen font lacks still comes from ours.
    fonts.font_data.insert("inter".into(), Arc::new(text.clone()));
    if own.is_none() { fonts.font_data.insert("text-medium".into(), Arc::new(medium)); }
    let (text, heavy) = own.unwrap_or((text, heavy));
    fonts.font_data.insert("text".into(), Arc::new(text));
    fonts.font_data.insert("text-bold".into(), Arc::new(heavy));
    let family = fonts.families.entry(FontFamily::Proportional).or_default();
    family.insert(0, "text".into());
    family.insert(1, "inter".into());
    // System fonts have letters that the others lack.
    for (name, paths) in [
        ("more", [r"C:\Windows\Fonts\segoeui.ttf", "/usr/share/fonts/noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"]),
        ("emoji", [r"C:\Windows\Fonts\seguiemj.ttf", "/usr/share/fonts/noto/NotoColorEmoji.ttf", "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf"]),
    ] {
        if let Some(bytes) = paths.iter().find_map(|p| mapped(p)) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
            family.push(name.into());
        }
    }
    let family = family.clone();
    let mut faces = family.clone();
    if let Some(i) = faces.iter().position(|f| f == "emoji") { faces.swap(0, i); }
    let mut bold = family.clone();
    bold.insert(0, "text-bold".into());
    fonts.families.insert(bold_family(), bold);
    let mut medium = family.clone();
    if fonts.font_data.contains_key("text-medium") { medium.insert(0, "text-medium".into()); }
    fonts.families.insert(medium_family(), medium);
    // Shapes on a grid of their own, which must not be bent to that of the pixels.
    let mut icons = FontData::from_static(include_bytes!("../../assets/icons.ttf"));
    icons.tweak.hinting = Some(false);
    fonts.font_data.insert("icons".into(), Arc::new(icons));
    fonts.families.insert(super::icon::family(), vec!["icons".into()]);
    fonts.families.insert(FontFamily::Name("faces".into()), faces);
    ctx.set_fonts(fonts);
}

pub fn install(ctx: &Context) {
    fonts(ctx, "");
    #[cfg(not(windows))]
    ctx.add_font_provider(Arc::new(any_font));

    ctx.replace_widget_theme::<ButtonStyle>(Shapes);
    ctx.replace_widget_theme::<TextEditStyle>(Shapes);
    visuals(ctx);
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(TextStyle::Body, FontId::proportional(15.0));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(15.0));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(13.0));
        s.text_styles.insert(TextStyle::Monospace, FontId::monospace(13.5));
        s.text_styles.insert(TextStyle::Heading, FontId::new(22.0, bold_family()));
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(16.0, 7.0);
        // As tall as a button, so labels next to one line up with it.
        s.spacing.interact_size.y = 32.0;
        s.spacing.icon_width = 18.0;
        // Rows of menus run from edge to edge.
        s.spacing.menu_margin = Margin::symmetric(0, 8);
    });
}

fn visuals(ctx: &Context) {
    for (theme, p, mut v) in [(Theme::Dark, colours(true), Visuals::dark()), (Theme::Light, colours(false), Visuals::light())] {
        v.panel_fill = p.page;
        v.window_fill = p.page;
        v.window_stroke = Stroke::new(1.0, p.border);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(12);
        v.popup_shadow = egui::Shadow { offset: [0, 4], blur: 24, spread: 0, color: Color32::from_black_alpha(26) };
        v.window_shadow = v.popup_shadow;
        v.extreme_bg_color = p.hover;
        v.text_edit_bg_color = Some(p.page);
        v.hyperlink_color = p.link;
        v.selection.bg_fill = p.accent.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, p.text);
        v.override_text_color = Some(p.text);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(99);
            w.expansion = 0.0;
            w.weak_bg_fill = p.hover;
            w.bg_stroke = Stroke::new(1.0, p.border);
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
        v.widgets.inactive.weak_bg_fill = p.page;
        // What a slider runs on has no border, so it has to stand out by itself.
        v.widgets.inactive.bg_fill = p.line;
        v.widgets.hovered.weak_bg_fill = p.hover;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.muted);
        // Ticks and dots.
        v.widgets.inactive.fg_stroke = Stroke::new(2.0, p.accent);
        v.widgets.hovered.fg_stroke = Stroke::new(2.0, p.accent);
        v.widgets.active.fg_stroke.color = p.text;
        // Each blink would draw the whole window anew, twice a second for as long as it is in use.
        v.text_cursor.blink = false;
        ctx.set_visuals_of(theme, v);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn themes_of_element_are_read() {
        let (name, dark, p) = super::read(r##"{"name":"Deep Purple","is_dark":true,"colors":{"accent-color":"#6503b3","timeline-background-color":"#181b21","username-colors":["#ff0000"]}}"##).unwrap();
        assert_eq!((name.as_str(), dark, p.accent, p.page, p.text), ("Deep Purple", true, super::c(0x6503b3), super::c(0x181b21), super::DARK.text));
        assert!(super::read("{}").is_none() && super::read("no").is_none() && super::read(super::CONTRAST).is_some());
    }
}
