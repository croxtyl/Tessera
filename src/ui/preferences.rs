//! The user's own settings.
use super::*;
use crate::{backend::account::{Action, RULES}, settings::Settings, slash};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab { #[default] Account, Sessions, Look, Notifications, Preferences, Keyboard, Sidebar, Calls, Security, Encryption, Labs, About }

/// Something that needs the password before it happens.
enum Ask { Devices(Vec<String>), Deactivate { erase: bool }, Identity }

#[derive(Default)]
pub(super) struct Page {
    tab: Tab, name: String, status: String, old: String, new: String, again: String, passphrase: String, recovery: String, keyword: String,
    country: String, phone: String, code: String, list: String, unwanted: String, reason: String, theme: String, fetch: Option<String>, email: String, device: Option<(String, String)>, picked: Vec<String>, ask: Option<Ask>, password: String, sure: bool,
}

impl Page {
    pub fn open(state: &State) -> Self { Self { name: state.me.name.clone(), status: state.presence.get(&state.me.user_id).map(|p| p.said.clone()).unwrap_or_default(), ..Self::default() } }
    pub fn sessions(state: &State) -> Self { Self { tab: Tab::Sessions, ..Self::open(state) } }
    pub fn calls(state: &State) -> Self { Self { tab: Tab::Calls, ..Self::open(state) } }
    /// Verifying this session, and the recovery key.
    pub fn encryption(state: &State) -> Self { Self { tab: Tab::Encryption, ..Self::open(state) } }
    pub fn security(state: &State) -> Self { Self { tab: Tab::Security, ..Self::open(state) } }
    /// Passwords shouldn't outlive the dialog.
    pub fn forget(&mut self) { *self = Self::default(); }
}

impl Interface {
    pub(super) fn preferences(&mut self, ui: &mut Ui, state: &State, pics: &mut Pictures, done: &mut bool, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let page = &mut self.preferences;
        let tabs = [(Tab::Account, Icon::Person, t("Account")), (Tab::Sessions, Icon::Devices, t("Sessions")), (Tab::Look, Icon::Eye, t("Appearance")), (Tab::Notifications, Icon::Bell, t("Notifications")), (Tab::Preferences, Icon::Preferences, t("Preferences")), (Tab::Keyboard, Icon::Keyboard, t("Keyboard")), (Tab::Sidebar, Icon::Sidebar, t("Sidebar")), (Tab::Calls, Icon::VideoOutline, t("Voice & Video")), (Tab::Security, Icon::Lock, t("Security & Privacy")), (Tab::Encryption, Icon::Key, t("Encryption")), (Tab::Labs, Icon::Labs, t("Labs")), (Tab::About, Icon::Help, t("Help & About"))];
        ui.horizontal(|ui| {
            let here = tabs.iter().find(|x| x.0 == page.tab).map_or("", |x| x.2);
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(RichText::new(format!("{}:", t("Settings"))).size(24.0));
            ui.label(RichText::new(here).size(24.0).family(theme::bold_family()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| if side::shut(ui, Icon::Close, t("Close")) { *done = true; });
        });
        ui.add_space(8.0);
        let mut settings = state.settings.clone();
        let tall = (ui.ctx().content_rect().height() - 180.0).clamp(240.0, 640.0);
        ui.horizontal_top(|ui| {
            // In a small window only the pictures of the tabs fit.
            let wide = if ui.available_width() < 640.0 { 46.0 } else { 220.0 };
            ui.allocate_ui_with_layout(vec2(wide, tall), Layout::top_down_justified(Align::Min), |ui| ScrollArea::vertical().id_salt("tabs").auto_shrink([false, true]).max_height(tall).show(ui, |ui| {
                ui.set_width(wide);
                ui.spacing_mut().item_spacing.y = 2.0;
                for (choice, icon, name) in tabs {
                    if tab(ui, icon, name, page.tab == choice) {
                        page.tab = choice;
                        page.ask = None;
                        if choice == Tab::Sessions { out.push(Command::Account(Action::LoadDevices)); }
                        if choice == Tab::Calls { out.push(Command::FindDevices); }
                    }
                }
            }));
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.set_height(tall);
                ScrollArea::vertical().id_salt(page.tab as u8).auto_shrink(false).show(ui, |ui| {
                    ui.set_width(ui.available_width() - 12.0);
                    if page.ask.is_some() { return confirm(ui, page, state, out); }
                    match page.tab {
                        Tab::Account => account(ui, page, state, pics, done, out),
                        Tab::Sessions => sessions(ui, page, state, done, out),
                        Tab::Look => { look(ui, page, &mut settings); if let Some(address) = page.fetch.take() { out.push(Command::FetchTheme(address)); } }
                        Tab::Notifications => {
                            switch(ui, &mut settings.notifications, t("Show notifications on this computer"), "");
                            ui.add_enabled_ui(settings.notifications, |ui| { switch(ui, &mut settings.notification_text, t("Include the message"), ""); switch(ui, &mut settings.sounds, t("Play sounds"), ""); });
                            headline(ui, t("For the whole account"));
                            for (id, name) in RULES { if let Some(on) = state.account.rules.get(id) { let mut on = *on; if switch(ui, &mut on, t(name), "").changed() { out.push(Command::Account(Action::Rule { id: id.into(), on })); } } }
                            headline(ui, t("Keywords"));
                            ui.label(RichText::new(t("Messages with these words count as mentions.")).small().color(p.muted));
                            for word in &state.account.keywords { ui.horizontal(|ui| { ui.label(word); if ui.small_button(t("Remove")).clicked() { out.push(Command::Account(Action::Keyword { word: word.clone(), on: false })); } }); }
                            ui.horizontal(|ui| {
                                ui.add(TextEdit::singleline(&mut page.keyword).desired_width(200.0));
                                if ui.add_enabled(!page.keyword.trim().is_empty(), egui::Button::new(t("Add"))).clicked() { out.push(Command::Account(Action::Keyword { word: std::mem::take(&mut page.keyword).trim().into(), on: true })); }
                            });
                        }
                        Tab::Preferences => general(ui, &mut settings, state, out),
                        Tab::Keyboard => shortcuts(ui),
                        Tab::Sidebar => {
                            headline(ui, t("Spaces to show"));
                            ui.label(RichText::new(t("Spaces are ways to group rooms and people. Alongside the spaces you're in, you can use some pre-built ones too.")).color(p.muted));
                            ui.add_space(8.0);
                            ui.label(RichText::new(t("Home")).family(theme::bold_family()));
                            ui.label(RichText::new(t("Home is useful for getting an overview of everything.")).small().color(p.muted));
                            switch(ui, &mut settings.home_all, t("Show all rooms"), t("Show all your rooms in Home, even if they're in a space."));
                            ui.add_space(8.0);
                            switch(ui, &mut settings.wide_rail, t("Show the names of spaces"), "");
                        }
                        Tab::Calls => calls(ui, &mut settings, state),
                        Tab::Security => security(ui, page, &mut settings, state, out),
                        Tab::Encryption => encryption(ui, page, &mut settings, state, done, out),
                        Tab::Labs => {
                            ui.label(RichText::new(t("Feeling experimental? Try out our latest ideas in development. These features are not finalised; they may be unstable, may change, or may be dropped altogether.")).color(p.muted));
                            ui.add_space(8.0);
                            switch(ui, &mut settings.view.maths, t("Read and write formulas between dollar signs (LaTeX)"), "");
                            switch(ui, &mut settings.new_calls, t("Use the newer call signalling where the server supports it"), t("Others need the newest version of their app for this. Leave it off if someone can't hear you."));
                            headline(ui, t("Developer"));
                            switch(ui, &mut settings.developer, t("Developer mode"), "");
                            if settings.developer { switch(ui, &mut settings.view.hidden, t("Show every event in rooms"), t("Takes effect when a room is opened.")); }
                        }
                        Tab::About => {
                            for (label, value) in [(t("Version"), env!("CARGO_PKG_VERSION")), (t("Account"), &state.me.user_id), (t("Session"), &state.me.device_id), (t("Homeserver"), &state.me.homeserver)] { ui.horizontal(|ui| { ui.label(RichText::new(label).color(p.muted)); ui.add(egui::Label::new(value).selectable(true)); }); }
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(t("License")).color(p.muted));
                                if ui.link("AGPL-3.0-or-later").clicked() { let _ = open::that_detached("https://www.gnu.org/licenses/agpl-3.0.html"); }
                                if ui.link(t("Source code")).clicked() { let _ = open::that_detached(env!("CARGO_PKG_REPOSITORY")); }
                            });
                            ui.label(RichText::new(t("Free software that comes without any warranty.")).color(p.muted));
                            ui.add(egui::Label::new(RichText::new("© 2026 the Tessera authors. Icons, colours, measures and some texts: © Element Creations Ltd., New Vector Ltd., Vector Creations Ltd., OpenMarket Ltd.").small().color(p.muted)).wrap());
                            ui.add_space(8.0);
                            switch(ui, &mut settings.updates, t("Look for newer versions once a day"), "");
                        }
                    }
                });
            });
        });
        if settings != state.settings { out.push(Command::Configure(settings)); }
    }
}

fn account(ui: &mut Ui, page: &mut Page, state: &State, pics: &mut Pictures, done: &mut bool, out: &mut Vec<Command>) {
    let p = palette(ui.ctx());
    let act = Command::Account;
    ui.horizontal(|ui| {
        avatar(ui, &state.me.user_id, &state.me.name, state.me.avatar.as_deref(), 88.0, pics);
        if ui.button(t("Change picture")).clicked() { picker::ask(ui.ctx(), picker::Kind::Picture, |mut paths| Some(picker::Choice::Do(Command::Account(Action::SetPicture(Some(paths.pop()?)))))); }
        if state.me.avatar.is_some() && ui.button(t("Remove picture")).clicked() { out.push(act(Action::SetPicture(None))); }
    });
    entry(ui, t("Display name"), &mut page.name);
    if ui.add_enabled(page.name != state.me.name && !page.name.trim().is_empty(), egui::Button::new(t("Save name"))).clicked() { out.push(Command::SetDisplayName(page.name.trim().into())); }
    entry(ui, t("Status"), &mut page.status);
    if ui.button(t("Set status")).clicked() { out.push(act(Action::Status(page.status.trim().into()))); }
    if !state.account.contacts.is_empty() { ui.separator(); headline(ui, t("Email addresses and phone numbers")); }
    for (kind, address) in &state.account.contacts { ui.horizontal(|ui| { ui.label(address); if ui.small_button(t("Remove")).clicked() { out.push(act(Action::RemoveContact { kind: kind.clone(), address: address.clone() })); } }); }
    if state.account.password { match &state.account.new_email {
        None => { ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut page.email).hint_text(t("Add an email address")).desired_width(240.0));
            let fine = page.email.trim().split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.'));
            if ui.add_enabled(fine, egui::Button::new(t("Add"))).clicked() { out.push(act(Action::AddEmail(std::mem::take(&mut page.email)))); }
        }); }
        Some(address) => {
            ui.label(tf("Open the link that was mailed to {}, then confirm here.", &[address]));
            secret(ui, t("Your password"), &mut page.password);
            if ui.add_enabled(!page.password.is_empty(), egui::Button::new(t("Confirm"))).clicked() { out.push(act(Action::ConfirmEmail { password: std::mem::take(&mut page.password) })); }
        }
    } }
    if state.account.password { match &state.account.new_phone {
        None => { ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut page.country).hint_text("PL").char_limit(2).desired_width(32.0)).on_hover_text(t("The two letters of the country"));
            ui.add(TextEdit::singleline(&mut page.phone).hint_text(t("Add a phone number")).desired_width(196.0));
            let fine = page.country.len() == 2 && page.phone.chars().filter(char::is_ascii_digit).count() > 4;
            if ui.add_enabled(fine, egui::Button::new(t("Add"))).clicked() { out.push(act(Action::AddPhone { country: page.country.to_uppercase(), number: std::mem::take(&mut page.phone) })); }
        }); }
        Some(number) => {
            ui.label(tf("Enter the code that was sent to {}.", &[number]));
            entry(ui, t("Code"), &mut page.code);
            secret(ui, t("Your password"), &mut page.password);
            if ui.add_enabled(!page.password.is_empty() && !page.code.trim().is_empty(), egui::Button::new(t("Confirm"))).clicked() { out.push(act(Action::ConfirmPhone { code: std::mem::take(&mut page.code), password: std::mem::take(&mut page.password) })); }
        }
    } }
    ui.separator();
    if let Some(url) = state.account.manage.as_ref().filter(|u| links::safe(u)) {
        ui.label(t("Your server manages this account on its website."));
        if ui.button(t("Manage account")).clicked() { ui.ctx().open_url(egui::OpenUrl::new_tab(url)); }
    } else if state.account.password {
        headline(ui, t("Change password"));
        secret(ui, t("Current password"), &mut page.old);
        secret(ui, t("New password"), &mut page.new);
        secret(ui, t("New password again"), &mut page.again);
        if !page.again.is_empty() && page.again != page.new { ui.colored_label(p.alert, t("The new passwords differ.")); }
        if ui.add_enabled(!page.old.is_empty() && page.new.chars().count() >= 8 && page.new == page.again, egui::Button::new(t("Change password"))).clicked() {
            page.again.clear();
            out.push(act(Action::ChangePassword { old: std::mem::take(&mut page.old), new: std::mem::take(&mut page.new) }));
        }
    }
    ui.separator();
    ui.label(RichText::new(t("Signing out removes this session's keys. Without a recovery key, older encrypted messages may become unreadable.")).small().color(p.muted));
    if ui.button(RichText::new(t("Sign out")).color(p.alert)).clicked() { out.push(Command::SignOut); *done = true; }
    if state.account.manage.is_none() && ui.button(RichText::new(t("Delete account")).color(p.alert)).clicked() { page.sure = false; page.ask = Some(Ask::Deactivate { erase: false }); }
}

fn sessions(ui: &mut Ui, page: &mut Page, state: &State, done: &mut bool, out: &mut Vec<Command>) {
    let p = palette(ui.ctx());
    if ui.button(t("Sign in on another device")).on_hover_text(t("Shows a code for it to scan. It gets your message keys, too.")).clicked() { out.push(Command::ShareSignIn); }
    if state.devices.is_empty() { spinner(ui); }
    if !page.picked.is_empty() && ui.button(RichText::new(tf("Sign out selected ({})", &[&page.picked.len().to_string()])).color(p.alert)).clicked() { page.ask = Some(Ask::Devices(page.picked.clone())); }
    for d in &state.devices {
        Frame::new().fill(p.raised).corner_radius(8).inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if !d.current { let mut on = page.picked.contains(&d.id); if switch(ui, &mut on, "", "").changed() { if on { page.picked.push(d.id.clone()); } else { page.picked.retain(|i| *i != d.id); } } }
                ui.strong(if d.name.is_empty() { &d.id } else { &d.name });
                if d.current { ui.colored_label(p.accent, t("This session")); }
                if d.verified { ui.colored_label(p.good, t("Verified")); } else { ui.colored_label(p.alert, t("Not verified")); }
            });
            let seen = if d.seen_ms > 0 { tf("Last active {}", &[&format!("{} {}", day(d.seen_ms), clock(d.seen_ms))]) } else { String::new() };
            ui.label(RichText::new(format!("{}  {}  {seen}", d.id, d.address)).small().color(p.muted));
            match page.device.take() {
                Some((id, mut name)) if id == d.id => { ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut name).desired_width(220.0));
                    if ui.button(t("Save")).clicked() { out.push(Command::Account(Action::RenameDevice { id: id.clone(), name: name.trim().into() })); } else { page.device = Some((id, name)); }
                }); }
                other => { page.device = other; ui.horizontal(|ui| {
                    if ui.small_button(t("Rename")).clicked() { page.device = Some((d.id.clone(), d.name.clone())); }
                    if !d.verified && !d.current && ui.small_button(t("Verify")).clicked() { out.push(Command::VerifySession(d.id.clone())); *done = true; }
                    if !d.current && ui.small_button(t("Sign out")).clicked() { page.ask = Some(Ask::Devices(vec![d.id.clone()])); }
                }); }
            }
        });
    }
}

fn confirm(ui: &mut Ui, page: &mut Page, state: &State, out: &mut Vec<Command>) {
    let p = palette(ui.ctx());
    let Some(mut ask) = page.ask.take() else { return };
    let (title, text, button) = match &ask {
        Ask::Devices(_) => (t("Sign out these sessions?"), t("They lose access to your account right away."), t("Sign out")),
        Ask::Deactivate { .. } => (t("Delete your account?"), t("This can't be undone. You leave every room and nobody can use your address again."), t("Delete account")),
        Ask::Identity => (t("Reset your identity?"), t("Everyone will have to verify you again, and messages only stored in your backup are lost. Only do this if you lost every other session and your recovery key."), t("Reset")),
    };
    ui.heading(title);
    ui.label(text);
    if let Ask::Deactivate { erase } = &mut ask { switch(ui, erase, t("Also hide my messages from people who join later"), ""); switch(ui, &mut page.sure, t("I understand that my account will be gone"), ""); }
    if state.account.password { secret(ui, t("Your password"), &mut page.password); }
    let ready = (!state.account.password || !page.password.is_empty()) && (page.sure || !matches!(ask, Ask::Deactivate { .. }));
    let mut keep = true;
    ui.horizontal(|ui| {
        if ui.add_enabled(ready, egui::Button::new(RichText::new(button).color(p.alert))).clicked() {
            let password = std::mem::take(&mut page.password);
            out.push(Command::Account(match &ask { Ask::Devices(ids) => Action::RemoveDevices { ids: ids.clone(), password }, Ask::Deactivate { erase } => Action::Deactivate { password, erase: *erase }, Ask::Identity => Action::ResetIdentity { password } }));
            page.picked.clear();
            keep = false;
        }
        if ui.button(t("Cancel")).clicked() { keep = false; page.password.clear(); }
    });
    if keep { page.ask = Some(ask); }
}

fn look(ui: &mut Ui, page: &mut Page, settings: &mut Settings) {
    use crate::settings::Layout as Kind;
    let p = palette(ui.ctx());
    headline(ui, t("Theme"));
    let own = theme::read(&settings.colours).map(|t| t.0);
    let mut system = settings.look == Look::System && own.is_none();
    if switch(ui, &mut system, t("Match system theme"), "").changed() {
        settings.look = if system { settings.colours.clear(); Look::System } else if ui.visuals().dark_mode { Look::Dark } else { Look::Light };
    }
    let sketch = |colours: theme::Palette| move |ui: &Ui, rect: Rect| {
        ui.painter().rect_filled(rect, CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, colours.hover);
        let inside = rect.shrink2(vec2(18.0, 14.0));
        ui.painter().rect_filled(inside, 6, colours.page);
        ui.painter().circle_filled(inside.left_center() + vec2(16.0, 0.0), 8.0, colours.accent);
        for (y, wide, color) in [(-6.0, 0.35, colours.text), (6.0, 0.55, colours.muted)] { ui.painter().rect_filled(Rect::from_min_size(inside.left_center() + vec2(32.0, y - 2.5), vec2(inside.width() * wide, 5.0)), 2, color); }
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
        let size = vec2(204.0, 112.0);
        for (value, name, colours) in [(Look::Light, t("Light"), theme::LIGHT), (Look::Dark, t("Dark"), theme::DARK)] {
            if card(ui, size, own.is_none() && settings.look == value, name, sketch(colours)) { settings.look = value; settings.colours.clear(); }
        }
        if let Some((_, _, colours)) = theme::read(theme::CONTRAST) && card(ui, size, settings.colours == theme::CONTRAST, t("High contrast"), sketch(colours)) { settings.colours = theme::CONTRAST.into(); }
        if let Some(name) = own.filter(|_| settings.colours != theme::CONTRAST) { card(ui, size, true, &name, sketch(p)); }
    });
    egui::CollapsingHeader::new(t("Add custom theme")).show(ui, |ui| {
        ui.label(RichText::new(t("Paste the JSON of a theme made for Element, or its https address.")).small().color(p.muted));
        ui.add(TextEdit::multiline(&mut page.theme).desired_rows(3).desired_width(f32::INFINITY).font(egui::TextStyle::Monospace));
        let text = page.theme.trim();
        let web = text.starts_with("https://") && !text.contains(char::is_whitespace);
        let known = theme::read(text).is_some();
        if !text.is_empty() && !web && !known { ui.colored_label(p.alert, t("That isn't a theme.")); }
        if ui.add_enabled(web || known, egui::Button::new(t("Use this theme"))).clicked() {
            if known { settings.colours = std::mem::take(&mut page.theme); } else { page.fetch = Some(std::mem::take(&mut page.theme).trim().to_owned()); }
        }
    });
    headline(ui, t("Message layout"));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
        for (value, name) in [(Kind::Modern, t("Modern")), (Kind::Bubbles, t("Message bubbles")), (Kind::Irc, t("IRC (experimental)"))] {
            let drawn = move |ui: &Ui, rect: Rect| {
                let bar = |x: f32, y: f32, wide: f32, color: Color32| { ui.painter().rect_filled(Rect::from_min_size(rect.min + vec2(x, y), vec2(wide, 6.0)), 3, color); };
                let name = theme::tile("@a:x", ui.visuals().dark_mode).1;
                match value {
                    Kind::Modern => { ui.painter().circle_filled(rect.min + vec2(26.0, 32.0), 10.0, p.raised); bar(46.0, 20.0, 40.0, name); bar(46.0, 34.0, 96.0, p.border); bar(46.0, 46.0, 70.0, p.border); }
                    Kind::Bubbles => {
                        ui.painter().rect_filled(Rect::from_min_size(rect.min + vec2(16.0, 12.0), vec2(92.0, 26.0)), 8, p.raised);
                        bar(26.0, 22.0, 60.0, p.border);
                        ui.painter().rect_filled(Rect::from_min_size(rect.min + vec2(74.0, 44.0), vec2(80.0, 22.0)), 8, p.tint);
                        bar(84.0, 52.0, 52.0, p.border);
                    }
                    Kind::Irc => for i in 0..3 { let y = 16.0 + 16.0 * i as f32; bar(16.0, y, 18.0, p.border); bar(42.0, y, 30.0, name); bar(80.0, y, 70.0 - 14.0 * i as f32, p.border); },
                }
            };
            if card(ui, vec2(204.0, 118.0), settings.view.layout == value, name, drawn) { settings.view.layout = value; }
        }
    });
    ui.add_space(8.0);
    switch(ui, &mut settings.compact, t("Show compact text and messages"), "");
    headline(ui, t("Font size"));
    let zoom = |z: f32| if z == 1.0 { tf("{} (default)", &["100%"]) } else { format!("{:.0}%", z * 100.0) };
    egui::ComboBox::from_id_salt("zoom").width(200.0).selected_text(zoom(settings.zoom)).show_ui(ui, |ui| for z in [0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0] { ui.selectable_value(&mut settings.zoom, z, zoom(z)); });
    headline(ui, t("Font"));
    // Reading every installed font takes a moment, so only once the list is opened.
    egui::ComboBox::from_id_salt("font").width(260.0).selected_text(if settings.font.is_empty() { "Inter" } else { &settings.font }).height(320.0).show_ui(ui, |ui| {
        ui.selectable_value(&mut settings.font, String::new(), "Inter");
        for name in theme::font_names() { ui.selectable_value(&mut settings.font, name.clone(), name); }
    });
    headline(ui, t("Image size in the timeline"));
    ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 24.0; ui.radio_value(&mut settings.view.large_pictures, false, t("Default")); ui.radio_value(&mut settings.view.large_pictures, true, t("Large")); });
}

/// The keys that do something, in groups.
fn shortcuts(ui: &mut Ui) {
    let p = palette(ui.ctx());
    for (title, keys) in slash::keys() {
        headline(ui, title);
        for (keys, what) in keys {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
            line(ui, rect.left_center(), rect.width() * 0.6, what, FontId::proportional(15.0), p.text);
            ui.interact(rect, ui.scope_id().with(what), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, what));
            // Each key looks like one, from the last to the first.
            let mut right = rect.right() - 4.0;
            for key in keys.split('+').rev() {
                let text = ui.painter().layout_no_wrap(key.trim().to_owned(), FontId::new(13.0, theme::medium_family()), p.text);
                let cap = Rect::from_min_size(egui::pos2(right - text.size().x - 14.0, rect.center().y - 13.0), vec2(text.size().x + 14.0, 26.0));
                ui.painter().rect(cap, 6, p.hover, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                ui.painter().galley(cap.center() - text.size() / 2.0, text, p.text);
                right = cap.left() - 6.0;
            }
        }
    }
}

fn general(ui: &mut Ui, settings: &mut Settings, state: &State, out: &mut Vec<Command>) {
    use crate::{backend::common::Action as Common, model::Previews};
    headline(ui, t("Application language"));
    let now = i18n::LANGUAGES.iter().find(|l| l.0 == settings.language).map_or(t("Match system"), |l| l.1);
    egui::ComboBox::from_id_salt("language").width(260.0).selected_text(now).show_ui(ui, |ui| {
        ui.selectable_value(&mut settings.language, String::new(), t("Match system"));
        for (code, name) in i18n::LANGUAGES { ui.selectable_value(&mut settings.language, code.into(), name); }
    });
    ui.add_space(8.0);
    switch(ui, &mut settings.spelling, t("Check spelling"), "");
    // Read once per second at most, as it looks at the disk.
    let id = egui::Id::unique("dictionaries");
    let now = ui.input(|i| i.time);
    let (at, books) = ui.data(|d| d.get_temp::<(f64, Vec<String>)>(id)).unwrap_or((f64::MIN, Vec::new()));
    let books = if now - at > 5.0 { let books = crate::spelling::installed(); ui.data_mut(|d| d.insert_temp(id, (now, books.clone()))); books } else { books };
    if settings.spelling {
        if books.is_empty() { ui.label(RichText::new(t("No dictionaries are installed. Add a Hunspell dictionary, such as hunspell-en_us, with your package manager.")).small()); }
        else { egui::ComboBox::from_id_salt("dictionary").width(260.0).selected_text(if settings.dictionary.is_empty() { t("Match system") } else { &settings.dictionary }).show_ui(ui, |ui| {
            ui.selectable_value(&mut settings.dictionary, String::new(), t("Match system"));
            for b in books { ui.selectable_value(&mut settings.dictionary, b.clone(), b); }
        }); }
    }
    headline(ui, t("Room list"));
    ui.add_enabled_ui(!settings.compact, |ui| switch(ui, &mut settings.last_messages, t("Show message previews"), ""));
    switch(ui, &mut settings.home_all, t("Show all rooms in Home"), t("Otherwise rooms of your spaces are only listed there."));
    headline(ui, t("Displaying time"));
    switch(ui, &mut settings.clock_24h, t("24-hour clock"), "");
    switch(ui, &mut settings.view.times, t("Always show message timestamps"), "");
    switch(ui, &mut settings.tell_zone, t("Let others see my local time"), t("Your time zone becomes part of your public profile."));
    ui.horizontal(|ui| {
        ui.label(t("Time zone"));
        egui::ComboBox::from_id_salt("zone").width(260.0).selected_text(if settings.view.zone.is_empty() { t("Match system") } else { &settings.view.zone }).height(320.0).show_ui(ui, |ui| {
            ui.selectable_value(&mut settings.view.zone, String::new(), t("Match system"));
            for zone in chrono_tz::TZ_VARIANTS { ui.selectable_value(&mut settings.view.zone, zone.name().into(), zone.name()); }
        });
    });
    headline(ui, t("Presence"));
    ui.label(RichText::new(t("Share your activity and status with others.")).small().color(palette(ui.ctx()).muted));
    switch(ui, &mut settings.send_receipts, t("Send read receipts"), "");
    switch(ui, &mut settings.send_typing, t("Send typing notifications"), "");
    switch(ui, &mut settings.send_presence, t("Let others see when I'm online"), "");
    headline(ui, t("Composer"));
    let writing = &mut settings.writing;
    switch(ui, &mut writing.replace_emoji, t("Automatically replace plain text Emoji"), "");
    switch(ui, &mut settings.markdown, t("Enable Markdown"), t("Start messages with /plain to send without markdown."));
    switch(ui, &mut writing.suggest_emoji, t("Enable Emoji suggestions while typing"), "");
    let mut held = !settings.enter_sends;
    if switch(ui, &mut held, t("Use Ctrl + Enter to send a message"), "").changed() { settings.enter_sends = !held; }
    switch(ui, &mut writing.surround, t("Surround selected text when typing special characters"), "");
    switch(ui, &mut writing.colon, t("Insert a trailing colon after user mentions at the start of a message"), "");
    switch(ui, &mut writing.stickers, t("Show stickers button"), "");
    switch(ui, &mut writing.polls, t("Show polls button"), "");
    switch(ui, &mut writing.clean_pictures, t("Remove place and camera from photos before sending"), "");
    headline(ui, t("Code blocks"));
    let view = &mut settings.view;
    switch(ui, &mut view.long_code, t("Expand code blocks by default"), "");
    switch(ui, &mut view.code_lines, t("Show line numbers in code blocks"), "");
    headline(ui, t("Images, GIFs and videos"));
    switch(ui, &mut view.play_gifs, t("Autoplay GIFs"), "");
    switch(ui, &mut view.play_videos, t("Autoplay videos"), t("Without sound"));
    switch(ui, &mut settings.link_previews, t("Preview links"), "");
    switch(ui, &mut settings.link_previews_encrypted, t("Preview links in encrypted rooms (tells your server about them)"), "");
    headline(ui, t("Timeline"));
    let view = &mut settings.view;
    switch(ui, &mut view.typing, t("Show typing notifications"), "");
    switch(ui, &mut view.deleted, t("Show a placeholder for removed messages"), "");
    switch(ui, &mut view.readers, t("Show read receipts sent by other users"), "");
    switch(ui, &mut settings.show_joins, t("Show join/leave messages (invites/removes/bans unaffected)"), "");
    switch(ui, &mut view.names, t("Show display name changes"), "");
    switch(ui, &mut view.effects, t("Show chat effects (animations when receiving e.g. confetti)"), "");
    switch(ui, &mut view.pictures, t("Show profile picture changes"), "");
    switch(ui, &mut view.big_emoji, t("Enable big emoji in chat"), "");
    switch(ui, &mut view.reaction_pictures, t("Render custom images in reactions"), "");
    switch(ui, &mut view.newest_after_sending, t("Jump to the bottom of the timeline when you send a message"), "");
    switch(ui, &mut view.older_by_itself, t("Load older messages by themselves while scrolling up"), t("Otherwise there is a button for that above the oldest message."));
    headline(ui, t("Moderation and safety"));
    let mut faces = state.common.invite_pictures;
    if switch(ui, &mut faces, t("Show pictures of rooms I'm invited to"), "").changed() { out.push(Command::Common(Common::InvitePictures(faces))); }
    switch(ui, &mut settings.load_pictures, t("Load pictures automatically"), "");
    ui.add_enabled_ui(settings.load_pictures, |ui| {
        ui.label(RichText::new(t("Show media in timeline")).small().color(palette(ui.ctx()).muted));
        let mut now = state.common.previews;
        for (value, name) in [(Previews::Off, t("Always hide")), (Previews::Private, t("In private rooms")), (Previews::On, t("Always show"))] { ui.radio_value(&mut now, value, name); }
        if now != state.common.previews { out.push(Command::Common(Common::Previews(now))); }
    });
    headline(ui, t("General"));
    switch(ui, &mut settings.autostart, t("Start automatically after system login"), "");
    switch(ui, &mut settings.warn_quit, t("Warn before quitting"), "");
    switch(ui, &mut settings.tray, t("Show an icon in the tray and keep running when the window closes"), "");
    if cfg!(windows) {
        switch(ui, &mut settings.open_links, t("Open Matrix links with this app"), "");
        switch(ui, &mut settings.shy, t("Hide this window from screenshots and screen sharing"), "");
    }
}

fn calls(ui: &mut Ui, settings: &mut Settings, state: &State) {
    let choice = |ui: &mut Ui, label: &str, value: &mut String, list: &[(String, String)]| ui.horizontal(|ui| {
        ui.label(label);
        let now = if value.is_empty() { t("Match system").to_owned() } else { list.iter().find(|d| d.0 == *value).map_or_else(|| t("Not connected").to_owned(), |d| d.1.clone()) };
        egui::ComboBox::from_id_salt(label).width(300.0).selected_text(now).show_ui(ui, |ui| {
            ui.selectable_value(value, String::new(), t("Match system"));
            for (id, name) in list { ui.selectable_value(value, id.clone(), name); }
        });
    });
    choice(ui, t("Microphone"), &mut settings.microphone, &state.hardware.microphones);
    choice(ui, t("Speaker"), &mut settings.speaker, &state.hardware.speakers);
    choice(ui, t("Camera"), &mut settings.camera, &state.hardware.cameras);
    headline(ui, t("Microphone"));
    switch(ui, &mut settings.calls.noise_suppression, t("Suppress noise"), "");
    switch(ui, &mut settings.calls.echo_cancellation, t("Remove echo"), "");
    switch(ui, &mut settings.calls.auto_gain, t("Adjust the loudness by itself"), "");
    headline(ui, t("Behind me"));
    ui.label(RichText::new(t("Your computer finds you in the picture by itself. Nothing is sent anywhere for that.")).small().color(palette(ui.ctx()).muted));
    ui.horizontal(|ui| call::backgrounds(ui, settings));
    switch(ui, &mut settings.calls.mirror, t("Mirror my own picture"), "");
    headline(ui, t("During a call"));
    switch(ui, &mut settings.calls.reactions, t("Show reactions"), "");
    switch(ui, &mut settings.calls.hand_timer, t("Show how long a hand has been up"), "");
    switch(ui, &mut settings.calls.sounds, t("Play a sound when someone comes, goes, reacts or raises a hand"), "");
    if settings.calls.sounds { ui.horizontal(|ui| { ui.label(t("Loudness")); ui.add(egui::Slider::new(&mut settings.calls.loudness, 0..=100).suffix("%")); }); }
    ui.separator();
    quality(ui, t("Camera"), &mut settings.calls.camera, &[360, 480, 720, 1080]);
    quality(ui, t("Shared screen"), &mut settings.calls.screen, &[]);
}

/// How sharp and how smooth something is sent. What isn't chosen is left to the app.
fn quality(ui: &mut Ui, label: &str, quality: &mut crate::settings::Quality, heights: &[u32]) {
    let choice = |ui: &mut Ui, id: &str, value: &mut u32, list: &[u32], name: &dyn Fn(u32) -> String| {
        let shown = |v: u32| if v == 0 { t("Automatic").to_owned() } else { name(v) };
        egui::ComboBox::from_id_salt((label, id)).width(100.0).selected_text(shown(*value)).show_ui(ui, |ui| for v in std::iter::once(0).chain(list.iter().copied()) { ui.selectable_value(value, v, shown(v)); });
    };
    ui.strong(label);
    ui.horizontal_wrapped(|ui| {
        if !heights.is_empty() { choice(ui, "height", &mut quality.height, heights, &|v| format!("{v}p")); }
        choice(ui, "fps", &mut quality.fps, &[5, 15, 30, 60], &|v| tf("{} per second", &[&v.to_string()]));
        choice(ui, "kbps", &mut quality.kbps, &[500, 1_000, 1_700, 3_000, 5_000, 8_000], &|v| format!("{} Mbit/s", f64::from(v) / 1000.0));
        egui::ComboBox::from_id_salt((label, "codec")).width(80.0).selected_text(quality.codec.to_uppercase()).show_ui(ui, |ui| for codec in crate::settings::CODECS { ui.selectable_value(&mut quality.codec, codec.into(), codec.to_uppercase()); });
    });
}

fn encryption(ui: &mut Ui, page: &mut Page, settings: &mut Settings, state: &State, done: &mut bool, out: &mut Vec<Command>) {
    let p = palette(ui.ctx());
    if state.verified { ui.colored_label(p.good, t("This session is verified.")); } else {
        ui.label(t("Verify this session to read older messages and show others it's yours."));
        if ui.button(t("Verify with another session")).clicked() { out.push(Command::Verify(None)); *done = true; }
        if state.recovery != Recovery::Disabled { ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut page.recovery).password(true).hint_text(t("Recovery key")).desired_width(240.0));
            if ui.add_enabled(!page.recovery.trim().is_empty(), egui::Button::new(t("Use key"))).clicked() { out.push(Command::Recover(std::mem::take(&mut page.recovery))); }
        }); }
    }
    if state.verified && ui.button(if state.recovery == Recovery::Enabled { t("Replace recovery key") } else { t("Set up recovery") }).clicked() { out.push(Command::CreateRecoveryKey); *done = true; }
    if state.recovery == Recovery::Enabled && ui.button(t("Turn off recovery")).clicked() { out.push(Command::Account(Action::TurnOffRecovery)); }
    switch(ui, &mut settings.only_verified, t("Only let verified sessions read my messages and hear my calls"), "");
    if settings.only_verified { ui.label(RichText::new(t("People you haven't verified can't read what you write. For messages this counts from the next start of the app.")).small().color(p.muted)); }
    headline(ui, t("Message keys"));
    ui.label(RichText::new(t("Move the keys of your encrypted messages to or from another app.")).small().color(p.muted));
    secret(ui, t("Passphrase for the file"), &mut page.passphrase);
    ui.horizontal(|ui| {
        let ready = page.passphrase.chars().count() >= 8;
        if ui.add_enabled(ready, egui::Button::new(t("Export keys"))).clicked() {
            let passphrase = std::mem::take(&mut page.passphrase);
            picker::ask(ui.ctx(), picker::Kind::Save("message-keys.txt".into()), move |mut paths| Some(picker::Choice::Do(Command::Account(Action::ExportKeys { path: paths.pop()?, passphrase }))));
        }
        if ui.add_enabled(!page.passphrase.is_empty(), egui::Button::new(t("Import keys"))).clicked() {
            let passphrase = std::mem::take(&mut page.passphrase);
            picker::ask(ui.ctx(), picker::Kind::Open, move |mut paths| Some(picker::Choice::Do(Command::Account(Action::ImportKeys { path: paths.pop()?, passphrase }))));
        }
    });
    ui.separator();
    if ui.button(RichText::new(t("Reset identity")).color(p.alert)).clicked() { page.ask = Some(Ask::Identity); }
}

fn security(ui: &mut Ui, page: &mut Page, settings: &mut Settings, state: &State, out: &mut Vec<Command>) {
    let p = palette(ui.ctx());
    if state.common.can_block {
        let mut on = state.common.invites_blocked;
        if switch(ui, &mut on, t("Block all invitations"), "").on_hover_text(t("Your server turns them down before you see them.")).changed() { out.push(Command::Common(crate::backend::common::Action::BlockInvites(on))); }
    }
    switch(ui, &mut settings.relay_only, t("Hide my IP address in direct calls (goes through your server's relay)"), "");
    headline(ui, t("Ignored people"));
    if state.account.ignored.is_empty() { ui.label(RichText::new(t("Nobody")).color(p.muted)); }
    for user in &state.account.ignored { ui.horizontal(|ui| { ui.label(user); if ui.small_button(t("Stop ignoring")).clicked() { out.push(Command::Account(Action::Ignore { user: user.clone(), on: false })); } }); }
    headline(ui, t("Ban lists"));
    ui.label(RichText::new(t("Lists in rooms that name people and servers. You won't see what these write, nor their invitations.")).small().color(p.muted));
    use crate::backend::lists::Action as Lists;
    let list = |action| Command::Common(crate::backend::common::Action::Lists(action));
    for (id, name) in &state.common.lists { ui.horizontal(|ui| {
        ui.label(name).on_hover_text(id);
        ui.label(RichText::new(tf("{} rules", &[&state.common.banned.iter().filter(|b| b.list == *id).count().to_string()])).small().color(p.muted));
        if ui.small_button(t("Stop following")).clicked() { out.push(list(Lists::Unfollow(id.clone()))); }
    }); }
    ui.horizontal(|ui| {
        ui.add(TextEdit::singleline(&mut page.list).hint_text(t("Address of a list, like #bans:server")).desired_width(280.0));
        if ui.add_enabled(page.list.trim().starts_with(['#', '!']), egui::Button::new(t("Follow"))).clicked() { out.push(list(Lists::Follow(std::mem::take(&mut page.list)))); }
    });
    ui.label(RichText::new(t("Your own list")).small().color(p.muted));
    for rule in state.common.banned.iter().filter(|b| Some(&b.list) == state.common.own_list.as_ref()) { ui.horizontal(|ui| {
        ui.label(&rule.what).on_hover_text(&rule.reason);
        if ui.small_button(t("Remove")).clicked() { out.push(list(Lists::Remove(rule.what.clone()))); }
    }); }
    ui.horizontal(|ui| {
        ui.add(TextEdit::singleline(&mut page.unwanted).hint_text(t("@person:server or server, * for anything")).desired_width(280.0));
        ui.add(TextEdit::singleline(&mut page.reason).hint_text(t("Reason (optional)")).desired_width(140.0));
        if ui.add_enabled(!page.unwanted.trim().is_empty(), egui::Button::new(t("Hide"))).clicked() { out.push(list(Lists::Add { what: std::mem::take(&mut page.unwanted), reason: std::mem::take(&mut page.reason) })); }
    });
}
