//! Creating an account, signing in through a browser, and account settings.
use super::{Shared, background};
use crate::model::{Account, Device, SignUp};
use anyhow::{Context, Result, bail};
use matrix_sdk::{
    Client,
    authentication::oauth::registration::{ApplicationType, ClientMetadata, Localized, OAuthGrantType},
    encryption::CrossSigningResetAuthType,
    ruma::{
        DeviceId, OwnedDeviceId, UserId,
        api::client::{account::register::v3 as register, uiaa::{AuthData, AuthFlow, AuthType, Dummy, FallbackAcknowledgement, Password, RegistrationToken, UiaaInfo, UserIdentifier}},
        events::ignored_user_list::IgnoredUserListEventContent, push::RuleKind, serde::Raw,
    },
    utils::local_server::LocalServerBuilder,
};
use std::{path::PathBuf, time::Duration};
use url::Url;

#[derive(Clone, Debug)]
pub enum Action {
    Load,
    LoadDevices,
    RenameDevice { id: String, name: String },
    RemoveDevices { ids: Vec<String>, password: String },
    ExportKeys { path: PathBuf, passphrase: String },
    ImportKeys { path: PathBuf, passphrase: String },
    ChangePassword { old: String, new: String },
    Deactivate { password: String, erase: bool },
    SetPicture(Option<PathBuf>),
    Ignore { user: String, on: bool },
    Keyword { word: String, on: bool },
    Rule { id: String, on: bool },
    ResetIdentity { password: String },
    TurnOffRecovery,
    RemoveContact { kind: String, address: String },
    /// Asks the server to mail a link to this address.
    AddEmail(String),
    /// With the two letters of its country. A code arrives as a text message.
    AddPhone { country: String, number: String },
    ConfirmPhone { code: String, password: String },
    /// Once the link was opened.
    ConfirmEmail { password: String },
    Status(String),
}

/// Rules shown as switches in the settings, by their Matrix name.
pub const RULES: [(&str, &str); 8] = [
    (".m.rule.master", "Pause all notifications"),
    (".m.rule.is_user_mention", "When someone mentions me"),
    (".m.rule.is_room_mention", "When someone mentions the whole room"),
    (".m.rule.room_one_to_one", "Messages in direct chats"),
    (".m.rule.message", "Every message in rooms"),
    (".m.rule.invite_for_me", "Invitations"),
    (".m.rule.call", "Calls"),
    (".m.rule.suppress_notices", "Hide messages from bots"),
];

fn kind(rule: &str) -> RuleKind {
    match rule { ".m.rule.room_one_to_one" | ".m.rule.message" | ".m.rule.call" => RuleKind::Underride, _ => RuleKind::Override }
}

/// What the server is told about this app.
pub fn metadata(way: OAuthGrantType) -> Result<Raw<ClientMetadata>> {
    // Servers insist on a homepage.
    let home = Url::parse(env!("CARGO_PKG_REPOSITORY"))?;
    let mut data = ClientMetadata::new(ApplicationType::Native, vec![way], Localized::new(home, None));
    data.client_name = Some(Localized::new("Tessera".into(), None));
    Ok(Raw::new(&data)?)
}

/// Opens a page the server named. Anything but a web address could start a program instead.
pub(super) fn visit(client: &Client, page: &str) -> Result<()> {
    let page = Url::parse(page).context("the server gave an address that makes no sense")?;
    // Only a server that is itself without encryption, as in tests, may do this without.
    if page.scheme() != "https" && !(page.scheme() == "http" && client.homeserver().scheme() == "http") { bail!("the server gave an address that isn't secure"); }
    Ok(open::that_detached(page.as_str())?)
}

/// The address that is being added: our secret, and the server's name for the attempt.
static ADDING: std::sync::Mutex<Option<(matrix_sdk::ruma::OwnedClientSecret, matrix_sdk::ruma::OwnedSessionId)>> = std::sync::Mutex::new(None);
/// Where the code from the text message goes.
static SUBMIT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Signs in, or up, on the server's own pages. `device` continues a session instead of making a new one.
pub async fn browser(client: &Client, create: bool, device: Option<&DeviceId>) -> Result<()> {
    let oauth = client.oauth();
    if oauth.server_metadata().await.is_err() {
        if create { bail!("this server doesn't let people sign up in the browser"); }
        let door = client.clone();
        let mut login = client.matrix_auth().login_sso(|url| async move { visit(&door, &url).map_err(|e| matrix_sdk::Error::UnknownError(e.into())) }).initial_device_display_name("Tessera");
        if let Some(id) = device { login = login.device_id(id.as_str()); }
        login.send().await?;
        return Ok(());
    }
    let (redirect, answer) = LocalServerBuilder::new().spawn().await?;
    let mut login = oauth.login(redirect.clone(), device.map(ToOwned::to_owned), Some(metadata(OAuthGrantType::AuthorizationCode { redirect_uris: vec![redirect.clone()] })?.into()), None);
    if create { login = login.prompt(vec![matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::Prompt::Create]); }
    let login = login.build().await.context("the server refused to start signing in")?;
    visit(client, login.url.as_str())?;
    let query = answer.await.context("the browser came back without an answer")?;
    oauth.finish_login(query.into()).await.context("sign-in was refused")?;
    // Shown in the list of sessions; not worth failing over.
    if let Some(id) = client.device_id() { let _ = client.rename_device(id, "Tessera").await; }
    Ok(())
}

/// Finds out how to register, without registering.
pub async fn look_up(client: &Client) -> Result<SignUp> {
    if client.oauth().server_metadata().await.is_ok() { return Ok(SignUp::Browser); }
    let Err(e) = client.matrix_auth().register(register::Request::new()).await else { bail!("the server answered in an unexpected way") };
    let Some(info) = e.as_uiaa_response() else { return Err(e).context("this server doesn't accept new accounts") };
    let token = info.flows.iter().all(|f| f.stages.contains(&AuthType::RegistrationToken));
    Ok(if token { SignUp::Token } else { SignUp::Password })
}

/// The steps left, preferring a way through that needs no browser.
fn next_step(info: &UiaaInfo) -> Option<AuthType> {
    let easy = |s: &AuthType| matches!(s, AuthType::Dummy | AuthType::RegistrationToken);
    let open = |f: &&AuthFlow| f.stages.iter().any(|s| !info.completed.contains(s));
    let flow = info.flows.iter().filter(open).min_by_key(|f| (f.stages.iter().filter(|s| !easy(s)).count(), f.stages.len()))?;
    flow.stages.iter().find(|s| !info.completed.contains(s)).cloned()
}

pub async fn register(client: &Client, user: &str, password: &str, token: &str) -> Result<()> {
    let (mut auth, mut opened) = (None, None);
    let limit = tokio::time::Instant::now() + Duration::from_secs(900);
    loop {
        let mut request = register::Request::new();
        (request.username, request.password) = (Some(user.into()), Some(password.into()));
        request.initial_device_display_name = Some("Tessera".into());
        request.auth = auth.take();
        let error = match client.matrix_auth().register(request).await { Ok(_) => return Ok(()), Err(e) => e };
        let Some(info) = error.as_uiaa_response() else { return Err(error).context("the server refused to create the account") };
        let step = next_step(info).context("the server didn't say how to continue")?;
        let session = info.session.clone();
        auth = Some(match step {
            AuthType::Dummy => { let mut a = Dummy::new(); a.session = session; AuthData::Dummy(a) }
            AuthType::RegistrationToken => {
                if let Some(problem) = &info.auth_error { bail!("the server didn't accept the registration token: {}", problem.message); }
                if token.is_empty() { bail!("this server asks for a registration token"); }
                let mut a = RegistrationToken::new(token.into()); a.session = session; AuthData::RegistrationToken(a)
            }
            // Captchas, terms and the like are the server's own web pages.
            step => {
                let session = session.context("the server didn't open a session")?;
                if opened.as_ref() != Some(&step) {
                    let mut page = client.homeserver().join(&format!("_matrix/client/v3/auth/{}/fallback/web", step.as_str()))?;
                    page.query_pairs_mut().append_pair("session", &session);
                    visit(client, page.as_str())?;
                    opened = Some(step);
                }
                if tokio::time::Instant::now() > limit { bail!("nobody finished signing up in the browser"); }
                tokio::time::sleep(Duration::from_secs(3)).await;
                AuthData::FallbackAcknowledgement(FallbackAcknowledgement::new(session))
            }
        });
    }
}

/// Answers the server's request to confirm something with the password.
fn confirm(client: &Client, error: &matrix_sdk::Error, password: &str) -> Result<Option<AuthData>> {
    let Some(info) = error.as_uiaa_response() else { return Ok(None) };
    if info.auth_error.is_some() { bail!("that password isn't right"); }
    if password.is_empty() { bail!("enter your password to confirm this"); }
    if !info.flows.iter().any(|f| f.stages.contains(&AuthType::Password)) { bail!("this server needs you to do this on its own website"); }
    let mut auth = Password::new(UserIdentifier::Matrix(matrix_sdk::ruma::api::client::uiaa::MatrixUserIdentifier::new(client.user_id().context("not signed in")?.to_string())), password.into());
    auth.session = info.session.clone();
    Ok(Some(AuthData::Password(auth)))
}

/// Runs a request that may have to be confirmed with the password.
macro_rules! confirmed {
    ($client:expr, $password:expr, |$auth:ident| $request:expr) => {{
        let $auth = None;
        match $request.await.map_err(matrix_sdk::Error::from) {
            Ok(done) => Ok(done),
            Err(error) => match confirm($client, &error, $password)? {
                Some(auth) => { let $auth = Some(auth); $request.await.map_err(matrix_sdk::Error::from).context("the server refused; check your password") }
                None => Err(anyhow::Error::from(error)),
            },
        }
    }};
}

pub(super) fn act(client: &Client, shared: &Shared, action: Action) {
    let (client, status) = (client.clone(), shared.clone());
    background(shared, async move { run(&client, &status, action).await });
}

async fn run(client: &Client, shared: &Shared, action: Action) -> Result<()> {
    let done = |text: &str| { let text = text.to_owned(); shared.update(|s| s.notice = Some(text)); };
    match action {
        Action::Load => load(client, shared, &client.notification_settings().await).await?,
        Action::LoadDevices => devices(client, shared).await?,
        Action::RenameDevice { id, name } => { client.rename_device(id.as_str().into(), &name).await?; devices(client, shared).await?; }
        Action::RemoveDevices { ids, password } => {
            let ids: Vec<OwnedDeviceId> = ids.into_iter().map(Into::into).collect();
            if client.oauth().full_session().is_some() { return manage(client, "org.matrix.session_end", ids.first().map(|i| i.as_str())).await; }
            confirmed!(client, &password, |auth| client.delete_devices(&ids, auth))?;
            devices(client, shared).await?;
            done("Signed out of the selected sessions");
        }
        Action::ExportKeys { path, passphrase } => { client.encryption().export_room_keys(path, &passphrase, |_| true).await?; done("Message keys exported"); }
        Action::ImportKeys { path, passphrase } => {
            let found = client.encryption().import_room_keys(path, &passphrase).await.context("couldn't read the keys; check the passphrase")?;
            done(&format!("Imported {} of {} message keys", found.imported_count, found.total_count));
        }
        Action::ChangePassword { old, new } => { confirmed!(client, &old, |auth| client.account().change_password(&new, auth))?; done("Password changed"); }
        Action::Deactivate { password, erase } => {
            confirmed!(client, &password, |auth| client.account().deactivate(None, auth, erase))?;
            shared.update(|s| s.error = Some("Your account has been deactivated.".into()));
        }
        Action::SetPicture(path) => {
            let url = match path {
                Some(path) => {
                    let mime = mime_guess::from_path(&path).first_or_octet_stream();
                    Some(client.account().upload_avatar(&mime, tokio::fs::read(path).await?).await?)
                }
                None => { client.account().set_avatar_url(None).await?; None }
            };
            shared.update(|s| s.me.avatar = url.map(|u| u.to_string()));
        }
        Action::Ignore { user, on } => {
            let user = UserId::parse(user)?;
            if on { client.account().ignore_user(&user).await?; } else { client.account().unignore_user(&user).await?; }
            tokio::time::sleep(Duration::from_millis(500)).await;
            load(client, shared, &client.notification_settings().await).await?;
        }
        Action::Keyword { word, on } => {
            let settings = client.notification_settings().await;
            if on { settings.add_keyword(word).await?; } else { settings.remove_keyword(&word).await?; }
            load(client, shared, &settings).await?;
        }
        Action::Rule { id, on } => {
            let settings = client.notification_settings().await;
            settings.set_push_rule_enabled(kind(&id), &id, on).await?;
            // The same choice exists twice, once for encrypted messages.
            let twin = match id.as_str() { ".m.rule.room_one_to_one" => Some(".m.rule.encrypted_room_one_to_one"), ".m.rule.message" => Some(".m.rule.encrypted"), _ => None };
            if let Some(twin) = twin { settings.set_push_rule_enabled(RuleKind::Underride, twin, on).await?; }
            load(client, shared, &settings).await?;
        }
        Action::ResetIdentity { password } => {
            if let Some(handle) = client.encryption().recovery().reset_identity().await? {
                let auth = match handle.auth_type() {
                    CrossSigningResetAuthType::Uiaa(info) => {
                        if password.is_empty() { bail!("enter your password to confirm this"); }
                        let mut auth = Password::new(UserIdentifier::Matrix(matrix_sdk::ruma::api::client::uiaa::MatrixUserIdentifier::new(client.user_id().context("not signed in")?.to_string())), password);
                        auth.session = Some(info.session().to_owned());
                        Some(AuthData::Password(auth))
                    }
                    CrossSigningResetAuthType::OAuth(info) => { visit(client, info.approval_url.as_str())?; None }
                };
                // Without a password this waits for the approval in the browser.
                handle.reset(auth.unwrap_or_else(|| AuthData::Dummy(Dummy::new()))).await?;
            }
            done("Your encryption identity was replaced. People you verified have to verify you again.");
        }
        Action::TurnOffRecovery => { client.encryption().recovery().disable().await?; done("Key backup and recovery are off"); }
        Action::RemoveContact { kind, address } => {
            client.account().delete_3pid(&address, kind.as_str().into(), None).await?;
            load(client, shared, &client.notification_settings().await).await?;
        }
        Action::AddEmail(address) => {
            let secret = matrix_sdk::ruma::ClientSecret::new();
            let answer = client.account().request_3pid_email_token(&secret, address.trim(), 1u32.into()).await.context("the server didn't send a mail")?;
            *ADDING.lock().unwrap() = Some((secret, answer.sid));
            shared.update(|s| s.account.new_email = Some(address.trim().to_owned()));
        }
        Action::AddPhone { country, number } => {
            let secret = matrix_sdk::ruma::ClientSecret::new();
            let answer = client.account().request_3pid_msisdn_token(&secret, country.trim(), number.trim(), 1u32.into()).await.context("the server can't send text messages, or not to this number")?;
            *ADDING.lock().unwrap() = Some((secret, answer.sid));
            *SUBMIT.lock().unwrap() = answer.submit_url;
            shared.update(|s| s.account.new_phone = Some(number.trim().to_owned()));
        }
        Action::ConfirmPhone { code, password } => {
            let (secret, sid) = ADDING.lock().unwrap().clone().context("add the number again")?;
            let submit = SUBMIT.lock().unwrap().clone();
            if let Some(url) = submit {
                anyhow::ensure!(url.starts_with("https://"), "the server wants the code sent over an unprotected connection");
                let answer: serde_json::Value = reqwest::Client::builder().https_only(true).timeout(Duration::from_secs(20)).build()?.post(url).json(&serde_json::json!({ "sid": sid, "client_secret": secret, "token": code.trim() })).send().await?.json().await?;
                anyhow::ensure!(answer["success"] == true, "that code isn't right");
            }
            confirmed!(client, &password, |auth| client.account().add_3pid(&secret, &sid, auth))?;
            ADDING.lock().unwrap().take();
            shared.update(|s| s.account.new_phone = None);
            load(client, shared, &client.notification_settings().await).await?;
        }
        Action::ConfirmEmail { password } => {
            let (secret, sid) = ADDING.lock().unwrap().clone().context("add the address again")?;
            confirmed!(client, &password, |auth| client.account().add_3pid(&secret, &sid, auth)).context("open the link in the mail first")?;
            ADDING.lock().unwrap().take();
            shared.update(|s| s.account.new_email = None);
            load(client, shared, &client.notification_settings().await).await?;
        }
        Action::Status(text) => {
            use matrix_sdk::ruma::presence::PresenceState;
            client.set_presence(PresenceState::Online, (!text.is_empty()).then(|| text.clone()), true).await?;
            // It is said again with every sign of being around.
            shared.update(|s| if let Some(mine) = s.presence.get_mut(&s.me.user_id) { mine.said = text; });
        }
    }
    Ok(())
}

/// Opens the server's account pages, optionally at one session.
async fn manage(client: &Client, action: &str, device: Option<&str>) -> Result<()> {
    let data = client.oauth().server_metadata().await?;
    let mut url = data.account_management_uri.context("the server has no page for managing accounts")?;
    url.query_pairs_mut().append_pair("action", action);
    if let Some(id) = device { url.query_pairs_mut().append_pair("device_id", id); }
    visit(client, url.as_str())
}

/// `settings` already knows of changes made through it, which the store only learns with the next sync.
async fn load(client: &Client, shared: &Shared, settings: &matrix_sdk::notification_settings::NotificationSettings) -> Result<()> {
    let ignored = match client.account().account_data::<IgnoredUserListEventContent>().await? {
        Some(raw) => raw.deserialize()?.ignored_users.keys().map(ToString::to_string).collect(),
        None => Vec::new(),
    };
    let mut rules = std::collections::BTreeMap::new();
    for (id, _) in RULES { if let Ok(on) = settings.is_push_rule_enabled(kind(id), id).await { rules.insert(id.to_owned(), on); } }
    let password = client.oauth().full_session().is_none();
    let manage = if password { None } else { client.oauth().server_metadata().await.ok().and_then(|m| m.account_management_uri).map(|u| u.to_string()) };
    let contacts = client.account().get_3pids().await.map(|r| r.threepids.into_iter().map(|t| (t.medium.to_string(), t.address)).collect()).unwrap_or_default();
    let account = Account { ignored, keywords: settings.enabled_keywords().await.into_iter().collect(), contacts, manage, rules, password, new_email: None, new_phone: None };
    shared.update(|s| { let (mail, phone) = (s.account.new_email.take(), s.account.new_phone.take()); s.account = Account { new_email: mail, new_phone: phone, ..account }; });
    Ok(())
}

pub(super) async fn devices(client: &Client, shared: &Shared) -> Result<()> {
    let own = client.user_id().context("not signed in")?;
    let known = client.encryption().get_user_devices(own).await?;
    let current = client.device_id().map(ToOwned::to_owned);
    let mut found: Vec<Device> = client.devices().await?.devices.into_iter().map(|d| Device {
        verified: known.get(&d.device_id).is_some_and(|k| k.is_verified()),
        current: Some(&d.device_id) == current.as_ref(),
        name: d.display_name.unwrap_or_default(), address: d.last_seen_ip.unwrap_or_default(),
        seen_ms: d.last_seen_ts.map_or(0, |t| t.0.into()), id: d.device_id.to_string(),
    }).collect();
    found.sort_by_key(|d| (!d.current, std::cmp::Reverse(d.seen_ms)));
    shared.update(|s| s.devices = found);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_takes_the_simplest_way() {
        let info = |text: &str| serde_json::from_str::<UiaaInfo>(text).unwrap();
        let flows = r#""flows":[{"stages":["m.login.recaptcha","m.login.terms"]},{"stages":["m.login.registration_token","m.login.dummy"]}]"#;
        assert_eq!(next_step(&info(&format!("{{{flows}}}"))), Some(AuthType::RegistrationToken));
        assert_eq!(next_step(&info(&format!(r#"{{{flows},"completed":["m.login.registration_token"]}}"#))), Some(AuthType::Dummy));
    }
}
