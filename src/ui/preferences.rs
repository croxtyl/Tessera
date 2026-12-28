//! The user's own settings.
use super::*;
use crate::{backend::account::{Action, RULES}, settings::Settings};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab { #[default] Account, Sessions, Look, Notifications, Messages, Calls, Security, About }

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
    pub fn security(state: &State) -> Self { Self { tab: Tab::Security, ..Self::open(state) } }
    /// Passwords shouldn't outlive the dialog.
    pub fn forget(&mut self) { *self = Self::default(); }
}

impl Interface {
    pub(super) fn preferences(&mut self, ui: &mut Ui, state: &State, pics: &mut Pictures, done: &mut bool, out: &mut Vec<Command>) {
        let p = palette(ui.ctx());
        let page = &mut self.preferences;
        ui.horizontal(|ui| {
            ui.heading(t("Settings"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| if icon_button(ui, Icon::Close, t("Close"), 32.0).clicked() { *done = true; });
        });
        ui.add_space(8.0);
        let mut settings = state.settings.clone();
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(200.0, 0.0), Layout::top_down_justified(Align::Min), |ui| {
                ui.set_width(200.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                for (choice, icon, name) in [(Tab::Account, Icon::Person, t("Account")), (Tab::Sessions, Icon::Devices, t("Sessions")), (Tab::Look, Icon::Eye, t("Appearance")), (Tab::Notifications, Icon::Bell, t("Notifications")), (Tab::Messages, Icon::Chat, t("Messages")), (Tab::Calls, Icon::Video, t("Voice and video")), (Tab::Security, Icon::Key, t("Security")), (Tab::About, Icon::Info, t("About"))] {
                    if tab(ui, icon, name, page.tab == choice) {
                        page.tab = choice;
                        page.ask = None;
                        if choice == Tab::Sessions { out.push(Command::Account(Action::LoadDevices)); }
                        if choice == Tab::Calls { out.push(Command::FindDevices); }
                    }
                }
            });
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.set_height((ui.ctx().content_rect().height() - 200.0).clamp(240.0, 560.0));
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.set_width(ui.available_width() - 12.0);
                    if page.ask.is_some() { return confirm(ui, page, state, out); }
                    match page.tab {
                        Tab::Account => account(ui, page, state, pics, done, out),
                        Tab::Sessions => sessions(ui, page, state, done, out),
                        Tab::Look => { look(ui, page, &mut settings); if let Some(address) = page.fetch.take() { out.push(Command::FetchTheme(address)); } }
                        Tab::Notifications => {
                            ui.checkbox(&mut settings.notifications, t("Show notifications on this computer"));
                            ui.add_enabled_ui(settings.notifications, |ui| { ui.checkbox(&mut settings.notification_text, t("Include the message")); ui.checkbox(&mut settings.sounds, t("Play sounds")); });
                            ui.separator();
                            ui.strong(t("For the whole account"));
                            for (id, name) in RULES { if let Some(on) = state.account.rules.get(id) { let mut on = *on; if ui.checkbox(&mut on, t(name)).changed() { out.push(Command::Account(Action::Rule { id: id.into(), on })); } } }
                            ui.separator();
                            ui.strong(t("Keywords"));
                            ui.label(RichText::new(t("Messages with these words count as mentions.")).small().color(p.muted));
                            for word in &state.account.keywords { ui.horizontal(|ui| { ui.label(word); if ui.small_button(t("Remove")).clicked() { out.push(Command::Account(Action::Keyword { word: word.clone(), on: false })); } }); }
                            ui.horizontal(|ui| {
                                ui.add(TextEdit::singleline(&mut page.keyword).desired_width(200.0));
                                if ui.add_enabled(!page.keyword.trim().is_empty(), egui::Button::new(t("Add"))).clicked() { out.push(Command::Account(Action::Keyword { word: std::mem::take(&mut page.keyword).trim().into(), on: true })); }
                            });
                        }
                        Tab::Messages => messages(ui, &mut settings, state, out),
                        Tab::Calls => calls(ui, &mut settings, state),
                        Tab::Security => security(ui, page, &mut settings, state, done, out),
                        Tab::About => {
                            for (label, value) in [(t("Version"), env!("CARGO_PKG_VERSION")), (t("Account"), &state.me.user_id), (t("Session"), &state.me.device_id), (t("Homeserver"), &state.me.homeserver)] { ui.horizontal(|ui| { ui.label(RichText::new(label).color(p.muted)); ui.add(egui::Label::new(value).selectable(true)); }); }
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(t("License")).color(p.muted));
                                ui.label("AGPL-3.0-or-later");
                                if ui.link(t("Source code")).clicked() { let _ = open::that_detached(env!("CARGO_PKG_REPOSITORY")); }
                            });
                            ui.label(RichText::new(t("Free software that comes without any warranty.")).color(p.muted));
                            ui.separator();
                            ui.checkbox(&mut settings.developer, t("Developer mode"));
                            if settings.developer { ui.checkbox(&mut settings.view.hidden, t("Show every event in rooms")).on_hover_text(t("Takes effect when a room is opened.")); }
                            if ui.button(t("Commands and shortcuts")).clicked() { self.dialog = Dialog::Help; }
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
        avatar(ui, &state.me.user_id, &state.me.name, state.me.avatar.as_deref(), 56.0, pics);
        if ui.button(t("Change picture")).clicked() { picker::ask(ui.ctx(), picker::Kind::Picture, |mut paths| Some(picker::Choice::Do(Command::Account(Action::SetPicture(Some(paths.pop()?)))))); }
        if state.me.avatar.is_some() && ui.button(t("Remove picture")).clicked() { out.push(act(Action::SetPicture(None))); }
    });
    entry(ui, t("Display name"), &mut page.name);
    if ui.add_enabled(page.name != state.me.name && !page.name.trim().is_empty(), egui::Button::new(t("Save name"))).clicked() { out.push(Command::SetDisplayName(page.name.trim().into())); }
    entry(ui, t("Status"), &mut page.status);
    if ui.button(t("Set status")).clicked() { out.push(act(Action::Status(page.status.trim().into()))); }
    if !state.account.contacts.is_empty() { ui.separator(); ui.strong(t("Email addresses and phone numbers")); }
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
        ui.strong(t("Change password"));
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
                if !d.current { let mut on = page.picked.contains(&d.id); if ui.checkbox(&mut on, "").changed() { if on { page.picked.push(d.id.clone()); } else { page.picked.retain(|i| *i != d.id); } } }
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
    if let Ask::Deactivate { erase } = &mut ask { ui.checkbox(erase, t("Also hide my messages from people who join later")); ui.checkbox(&mut page.sure, t("I understand that my account will be gone")); }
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
    use crate::settings::Layout;
    let p = palette(ui.ctx());
    let own = theme::read(&settings.colours).map(|t| t.0);
    ui.horizontal(|ui| {
        ui.label(t("Theme"));
        for (value, name) in [(Look::System, t("Like the system")), (Look::Dark, t("Dark")), (Look::Light, t("Light"))] {
            if ui.selectable_label(own.is_none() && settings.look == value, name).clicked() { settings.look = value; settings.colours.clear(); }
        }
        if ui.selectable_label(settings.colours == theme::CONTRAST, t("High contrast")).clicked() { settings.colours = theme::CONTRAST.into(); }
        if let Some(name) = own.filter(|_| settings.colours != theme::CONTRAST) { let _ = ui.selectable_label(true, name); }
    });
    egui::CollapsingHeader::new(t("Add a theme")).show(ui, |ui| {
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
    ui.horizontal(|ui| {
        ui.label(t("Message layout"));
        for (value, name) in [(Layout::Modern, t("Modern")), (Layout::Bubbles, t("Message bubbles")), (Layout::Irc, "IRC")] { ui.selectable_value(&mut settings.view.layout, value, name); }
    });
    ui.checkbox(&mut settings.compact, t("Compact layout"));
    ui.add_enabled(!settings.compact, egui::Checkbox::new(&mut settings.last_messages, t("Show the last message below each conversation")));
    let zoom = |z: f32| format!("{:.0}%", z * 100.0);
    ui.horizontal(|ui| { ui.label(t("Size")); egui::ComboBox::from_id_salt("zoom").selected_text(zoom(settings.zoom)).show_ui(ui, |ui| for z in [0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0] { ui.selectable_value(&mut settings.zoom, z, zoom(z)); }); });
    ui.horizontal(|ui| {
        ui.label(t("Font"));
        // Reading every installed font takes a moment, so only once the list is opened.
        egui::ComboBox::from_id_salt("font").selected_text(if settings.font.is_empty() { "Inter" } else { &settings.font }).height(320.0).show_ui(ui, |ui| {
            ui.selectable_value(&mut settings.font, String::new(), "Inter");
            for name in theme::font_names() { ui.selectable_value(&mut settings.font, name.clone(), name); }
        });
    });
    ui.horizontal(|ui| { ui.label(t("Pictures in messages")); ui.selectable_value(&mut settings.view.large_pictures, false, t("Normal")); ui.selectable_value(&mut settings.view.large_pictures, true, t("Large")); });
    ui.horizontal(|ui| {
        ui.label(t("Language"));
        let now = i18n::LANGUAGES.iter().find(|l| l.0 == settings.language).map_or(t("Like the system"), |l| l.1);
        egui::ComboBox::from_id_salt("language").selected_text(now).show_ui(ui, |ui| {
            ui.selectable_value(&mut settings.language, String::new(), t("Like the system"));
            for (code, name) in i18n::LANGUAGES { ui.selectable_value(&mut settings.language, code.into(), name); }
        });
    });
    ui.horizontal(|ui| {
        ui.label(t("Time zone"));
        egui::ComboBox::from_id_salt("zone").selected_text(if settings.view.zone.is_empty() { t("Like the system") } else { &settings.view.zone }).height(320.0).show_ui(ui, |ui| {
            ui.selectable_value(&mut settings.view.zone, String::new(), t("Like the system"));
            for zone in chrono_tz::TZ_VARIANTS { ui.selectable_value(&mut settings.view.zone, zone.name().into(), zone.name()); }
        });
    });
    ui.checkbox(&mut settings.tell_zone, t("Let others see my local time")).on_hover_text(t("Your time zone becomes part of your public profile."));
    ui.checkbox(&mut settings.clock_24h, t("24-hour clock"));
    ui.checkbox(&mut settings.view.times, t("Always show the time of messages"));
    ui.separator();
    ui.checkbox(&mut settings.tray, t("Show an icon in the tray and keep running when the window closes"));
    ui.checkbox(&mut settings.warn_quit, t("Ask before quitting"));
    ui.checkbox(&mut settings.autostart, t("Start with the computer"));
    ui.checkbox(&mut settings.updates, t("Look for newer versions once a day"));
    if cfg!(windows) {
        ui.checkbox(&mut settings.open_links, t("Open Matrix links with this app"));
        ui.checkbox(&mut settings.shy, t("Hide this window from screenshots and screen sharing"));
    }
}

fn messages(ui: &mut Ui, settings: &mut Settings, state: &State, out: &mut Vec<Command>) {
    use crate::{backend::common::Action as Common, model::Previews};
    ui.checkbox(&mut settings.enter_sends, t("Enter sends the message (otherwise Ctrl+Enter)"));
    ui.checkbox(&mut settings.markdown, t("Format messages with Markdown"));
    ui.checkbox(&mut settings.view.newest_after_sending, t("Go to the newest message after sending"));
    let writing = &mut settings.writing;
    ui.checkbox(&mut writing.suggest_emoji, t("Suggest emoji while typing"));
    ui.checkbox(&mut writing.replace_emoji, t("Turn typed faces like :) into emoji"));
    ui.checkbox(&mut writing.surround, t("Put quotes and brackets around marked text"));
    ui.checkbox(&mut writing.colon, t("Add a colon after a name at the start"));
    ui.checkbox(&mut writing.stickers, t("Offer stickers"));
    ui.checkbox(&mut writing.polls, t("Offer polls"));
    ui.checkbox(&mut writing.clean_pictures, t("Remove place and camera from photos before sending"));
    ui.separator();
    ui.strong(t("In the conversation"));
    ui.checkbox(&mut settings.show_joins, t("Show when people join or leave"));
    let view = &mut settings.view;
    ui.checkbox(&mut view.names, t("Show when people change their name"));
    ui.checkbox(&mut view.pictures, t("Show when people change their picture"));
    ui.checkbox(&mut view.deleted, t("Show where messages were deleted"));
    ui.checkbox(&mut view.readers, t("Show who has read messages"));
    ui.checkbox(&mut view.typing, t("Show who is typing"));
    ui.checkbox(&mut view.effects, t("Show effects like confetti"));
    ui.checkbox(&mut view.big_emoji, t("Show emoji on their own larger"));
    ui.checkbox(&mut view.reaction_pictures, t("Show pictures in reactions"));
    ui.checkbox(&mut view.maths, t("Read and write formulas between dollar signs (LaTeX)"));
    ui.checkbox(&mut view.long_code, t("Show long code completely"));
    ui.checkbox(&mut view.code_lines, t("Show line numbers in code"));
    ui.checkbox(&mut view.play_gifs, t("Play GIFs by themselves"));
    ui.checkbox(&mut view.play_videos, t("Play videos by themselves, without sound"));
    ui.separator();
    ui.checkbox(&mut settings.load_pictures, t("Load pictures automatically"));
    ui.add_enabled_ui(settings.load_pictures, |ui| ui.horizontal(|ui| {
        ui.label(t("In which rooms"));
        let mut now = state.common.previews;
        for (value, name) in [(Previews::On, t("All")), (Previews::Private, t("Private ones")), (Previews::Off, t("None"))] { ui.selectable_value(&mut now, value, name); }
        if now != state.common.previews { out.push(Command::Common(Common::Previews(now))); }
    }));
    let mut faces = state.common.invite_pictures;
    if ui.checkbox(&mut faces, t("Show pictures of rooms I'm invited to")).changed() { out.push(Command::Common(Common::InvitePictures(faces))); }
    ui.checkbox(&mut settings.link_previews, t("Preview links"));
    ui.checkbox(&mut settings.link_previews_encrypted, t("Preview links in encrypted rooms (tells your server about them)"));
    ui.separator();
    ui.checkbox(&mut settings.send_receipts, t("Let others see what I've read"));
    ui.checkbox(&mut settings.send_presence, t("Let others see when I'm online"));
    ui.checkbox(&mut settings.send_typing, t("Let others see when I'm typing"));
    ui.separator();
    ui.checkbox(&mut settings.spelling, t("Check spelling"));
    // Read once per second at most, as it looks at the disk.
    let id = egui::Id::unique("dictionaries");
    let now = ui.input(|i| i.time);
    let (at, books) = ui.data(|d| d.get_temp::<(f64, Vec<String>)>(id)).unwrap_or((f64::MIN, Vec::new()));
    let books = if now - at > 5.0 { let books = crate::spelling::installed(); ui.data_mut(|d| d.insert_temp(id, (now, books.clone()))); books } else { books };
    if books.is_empty() { ui.label(RichText::new(t("No dictionaries are installed. Add a Hunspell dictionary, such as hunspell-en_us, with your package manager.")).small()); }
    else { egui::ComboBox::from_id_salt("dictionary").selected_text(if settings.dictionary.is_empty() { t("Like the system") } else { &settings.dictionary }).show_ui(ui, |ui| {
        ui.selectable_value(&mut settings.dictionary, String::new(), t("Like the system"));
        for b in books { ui.selectable_value(&mut settings.dictionary, b.clone(), b); }
    }); }
}

fn calls(ui: &mut Ui, settings: &mut Settings, state: &State) {
    let choice = |ui: &mut Ui, label: &str, value: &mut String, list: &[(String, String)]| ui.horizontal(|ui| {
        ui.label(label);
        let now = if value.is_empty() { t("Like the system").to_owned() } else { list.iter().find(|d| d.0 == *value).map_or_else(|| t("Not connected").to_owned(), |d| d.1.clone()) };
        egui::ComboBox::from_id_salt(label).width(300.0).selected_text(now).show_ui(ui, |ui| {
            ui.selectable_value(value, String::new(), t("Like the system"));
            for (id, name) in list { ui.selectable_value(value, id.clone(), name); }
        });
    });
    choice(ui, t("Microphone"), &mut settings.microphone, &state.hardware.microphones);
    choice(ui, t("Speaker"), &mut settings.speaker, &state.hardware.speakers);
    choice(ui, t("Camera"), &mut settings.camera, &state.hardware.cameras);
    ui.separator();
    ui.strong(t("Microphone"));
    ui.checkbox(&mut settings.calls.noise_suppression, t("Suppress noise"));
    ui.checkbox(&mut settings.calls.echo_cancellation, t("Remove echo"));
    ui.checkbox(&mut settings.calls.auto_gain, t("Adjust the loudness by itself"));
    ui.separator();
    ui.strong(t("Behind me"));
    ui.label(RichText::new(t("Your computer finds you in the picture by itself. Nothing is sent anywhere for that.")).small().color(palette(ui.ctx()).muted));
    ui.horizontal(|ui| call::backgrounds(ui, settings));
    ui.checkbox(&mut settings.calls.mirror, t("Mirror my own picture"));
    ui.separator();
    ui.strong(t("During a call"));
    ui.checkbox(&mut settings.calls.reactions, t("Show reactions"));
    ui.checkbox(&mut settings.calls.hand_timer, t("Show how long a hand has been up"));
    ui.checkbox(&mut settings.calls.sounds, t("Play a sound when someone comes, goes, reacts or raises a hand"));
    if settings.calls.sounds { ui.horizontal(|ui| { ui.label(t("Loudness")); ui.add(egui::Slider::new(&mut settings.calls.loudness, 0..=100).suffix("%")); }); }
    ui.separator();
    quality(ui, t("Camera"), &mut settings.calls.camera, &[360, 480, 720, 1080]);
    quality(ui, t("Shared screen"), &mut settings.calls.screen, &[]);
    ui.separator();
    ui.checkbox(&mut settings.relay_only, t("Hide my IP address in direct calls (goes through your server's relay)"));
    ui.checkbox(&mut settings.new_calls, t("Use the newer call signalling where the server supports it"));
    if settings.new_calls { ui.label(RichText::new(t("Others need the newest version of their app for this. Leave it off if someone can't hear you.")).small().color(palette(ui.ctx()).muted)); }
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

fn security(ui: &mut Ui, page: &mut Page, settings: &mut Settings, state: &State, done: &mut bool, out: &mut Vec<Command>) {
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
    ui.checkbox(&mut settings.only_verified, t("Only let verified sessions read my messages and hear my calls"));
    if settings.only_verified { ui.label(RichText::new(t("People you haven't verified can't read what you write. For messages this counts from the next start of the app.")).small().color(p.muted)); }
    if state.common.can_block {
        let mut on = state.common.invites_blocked;
        if ui.checkbox(&mut on, t("Block all invitations")).on_hover_text(t("Your server turns them down before you see them.")).changed() { out.push(Command::Common(crate::backend::common::Action::BlockInvites(on))); }
    }
    ui.separator();
    ui.strong(t("Message keys"));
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
    ui.strong(t("Ignored people"));
    if state.account.ignored.is_empty() { ui.label(RichText::new(t("Nobody")).color(p.muted)); }
    for user in &state.account.ignored { ui.horizontal(|ui| { ui.label(user); if ui.small_button(t("Stop ignoring")).clicked() { out.push(Command::Account(Action::Ignore { user: user.clone(), on: false })); } }); }
    ui.separator();
    ui.strong(t("Ban lists"));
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
    ui.separator();
    if ui.button(RichText::new(t("Reset identity")).color(p.alert)).clicked() { page.ask = Some(Ask::Identity); }
}
