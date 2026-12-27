//! Signing in on another device, or on this one, by scanning a code instead of typing a password.
//! The code opens a private connection between the two, over which the message keys go along.
use super::Shared;
use crate::model::{Code, Link};
use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use matrix_sdk::{
    Client,
    authentication::oauth::{qrcode::{CheckCodeSender, GeneratedQrProgress, GrantLoginProgress, LoginProgress, QRCodeGrantLoginError, QRCodeLoginError}, registration::OAuthGrantType},
};
use std::sync::{Arc, Mutex};

/// Waits for the two digits that the other device shows.
pub(super) type Digits = Arc<Mutex<Option<CheckCodeSender>>>;

pub(super) fn code(bytes: &[u8]) -> Result<Code> {
    let code = qrcode::QrCode::new(bytes)?;
    Ok(Code { width: code.width(), dark: code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect() })
}

/// Hands on what the user typed.
pub(super) fn digits(shared: &Shared, number: u8) {
    let Some(sender) = shared.digits.lock().unwrap().take() else { return };
    shared.update(|s| s.link = Some(Link::Working));
    tokio::spawn(async move { if let Err(e) = sender.send(number).await { tracing::warn!("the digits came too late: {e}"); } });
}

fn stage(shared: &Shared, progress: GeneratedQrProgress) -> Result<()> {
    let link = match progress {
        GeneratedQrProgress::QrReady(data) => Link::Show(code(&data.to_bytes())?),
        GeneratedQrProgress::QrScanned(sender) => { *shared.digits.lock().unwrap() = Some(sender); Link::Digits }
    };
    shared.update(|s| s.link = Some(link));
    Ok(())
}

/// Shows a code with which another device signs in to this account.
pub(super) async fn share(client: &Client, shared: &Shared) -> Result<()> {
    shared.update(|s| s.link = Some(Link::Working));
    let oauth = client.oauth();
    if !oauth.check_qr_grant_login_support().await.is_ok_and(|s| s.can_generate()) { bail!("your server doesn't support signing in with a code"); }
    let grant = oauth.grant_login_with_qr_code().generate();
    let mut progress = Box::pin(grant.subscribe_to_progress());
    let mut work = std::pin::pin!(grant.into_future());
    loop { tokio::select! {
        done = &mut work => { done.map_err(|e| anyhow::anyhow!(refused(&e)))?; shared.update(|s| s.link = Some(Link::Done)); return Ok(()); }
        Some(now) = progress.next() => match now {
            GrantLoginProgress::Starting | GrantLoginProgress::Done => {}
            GrantLoginProgress::EstablishingSecureChannel(now) => stage(shared, now)?,
            GrantLoginProgress::WaitingForAuth { verification_uri, continuation_sender } => {
                super::account::visit(client, verification_uri.as_str())?;
                shared.update(|s| s.link = Some(Link::Browser(String::new())));
                continuation_sender.confirm().await?;
            }
            GrantLoginProgress::SyncingSecrets => shared.update(|s| s.link = Some(Link::Working)),
        },
    } }
}

fn refused(e: &QRCodeGrantLoginError) -> String { format!("the other device wasn't signed in: {e}") }

/// Signs in here, once a device that is signed in already has scanned the code.
pub(super) async fn sign_in(client: &Client, shared: &Shared) -> Result<()> {
    let oauth = client.oauth();
    if !oauth.check_qr_login_support().await.is_ok_and(|s| s.can_generate()) { bail!("this server doesn't support signing in with a code"); }
    let data = super::account::metadata(OAuthGrantType::DeviceCode)?.into();
    let login = oauth.login_with_qr_code(Some(&data)).generate();
    let mut progress = Box::pin(login.subscribe_to_progress());
    let mut work = std::pin::pin!(login.into_future());
    let done = loop { tokio::select! {
        done = &mut work => break done,
        Some(now) = progress.next() => match now {
            LoginProgress::Starting | LoginProgress::Done => {}
            LoginProgress::EstablishingSecureChannel(now) => stage(shared, now)?,
            LoginProgress::WaitingForToken { user_code } => shared.update(|s| s.link = Some(Link::Browser(user_code))),
            LoginProgress::SyncingSecrets => shared.update(|s| s.link = Some(Link::Working)),
        },
    } };
    match done {
        Ok(()) => {}
        Err(QRCodeLoginError::OAuth(e)) => return Err(e).context("the server refused the sign-in"),
        Err(e) => return Err(e).context("couldn't sign in with the code"),
    }
    // Shown in the list of sessions; not worth failing over.
    if let Some(id) = client.device_id() { let _ = client.rename_device(id, "Tessera").await; }
    Ok(())
}


#[cfg(test)]
mod tests {
    #[test]
    fn codes_are_square() {
        let code = super::code(b"MATRIX\x02\x00 and some more").unwrap();
        assert_eq!(code.dark.len(), code.width * code.width);
        // Every code has a dark corner that scanners look for.
        assert!(code.dark[..7].iter().all(|d| *d) && !code.dark[7]);
    }
}
