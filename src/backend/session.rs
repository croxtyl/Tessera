//! Signing in, and keeping the session between launches.
use super::keyring;
use anyhow::{Context, Result, bail};
use matrix_sdk::{
    AuthSession, Client, SessionMeta, SessionTokens, SqliteStoreConfig, ThreadingSupport, authentication::{matrix::MatrixSession, oauth::OAuthSession},
    encryption::{BackupDownloadStrategy, EncryptionSettings}, search_index::SearchIndexStoreKind,
};
use matrix_sdk_base::{crypto::CollectStrategy, cross_process_lock::CrossProcessLockConfig};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::{Path, PathBuf}};

/// What is needed to continue after a restart. Kept in the system keyring if
/// there is one, and otherwise in the session file itself.
#[derive(Serialize, Deserialize)]
struct Secrets {
    passphrase: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<MatrixSession>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    oauth: Option<OAuthSession>,
}

impl Secrets {
    fn of(client: &Client, passphrase: String) -> Result<Self> {
        let (session, oauth) = match client.session().context("not signed in")? {
            AuthSession::Matrix(s) => (Some(s), None),
            AuthSession::OAuth(s) => (None, Some(*s)),
            _ => bail!("this kind of session can't be kept"),
        };
        Ok(Self { passphrase, session, oauth })
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    homeserver: String,
    store: String,
    /// Missing while they are in the keyring.
    #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
    secrets: Option<Secrets>,
}

/// A client which has a store on disk but may not be signed in yet.
pub struct Prepared { pub client: Client, store: String, passphrase: String, unused: Option<PathBuf> }

/// A sign-in that didn't finish leaves nothing behind.
impl Drop for Prepared {
    fn drop(&mut self) { if let Some(dir) = self.unused.take() && let Err(e) = fs::remove_dir_all(dir) { tracing::warn!("couldn't remove an unused store: {e}"); } }
}

pub fn data_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("TESSERA_DATA_DIR") {
        return Ok(dir.into());
    }
    crate::profiles::home().context("no home directory")
}

fn file(dir: &Path) -> PathBuf { dir.join("session.json") }

/// Makes a folder that only this user can look into. An older one of ours is closed as well.
pub fn private_folder(dir: &Path) -> Result<()> {
    let mut folder = fs::DirBuilder::new();
    folder.recursive(true);
    #[cfg(unix)] std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    folder.create(dir)?;
    #[cfg(unix)] if file(dir).exists() { fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?; }
    Ok(())
}

/// Makes sure that no other copy of the app uses this folder, for as long as this one runs. The system lets go of
/// the lock by itself, even after a crash. False if this kind of disk has no locks.
fn own(dir: &Path) -> Result<bool> {
    static OWNED: std::sync::Mutex<Vec<(PathBuf, fs::File)>> = std::sync::Mutex::new(Vec::new());
    let mut owned = OWNED.lock().unwrap();
    if owned.iter().any(|o| o.0 == dir) { return Ok(true); }
    private_folder(dir)?;
    let file = fs::File::options().create(true).truncate(false).write(true).open(dir.join("in-use"))?;
    // One that was just closed may need a moment to finish.
    for _ in 0..30 {
        match file.try_lock() {
            Ok(()) => { owned.push((dir.to_owned(), file)); return Ok(true); }
            Err(fs::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(fs::TryLockError::Error(e)) => { tracing::warn!("can't lock the data folder: {e}"); return Ok(false); }
        }
    }
    bail!("Tessera is already running with this data")
}

/// How a secret for the databases begins that is a random key.
const RANDOM: &str = "key-";

async fn build(dir: &Path, homeserver: &str, store: &str, passphrase: &str) -> Result<Client> {
    let trusted = crate::settings::load(dir).only_verified;
    // Otherwise the SDK writes to the disk twenty times a second, to tell other copies that the keys are in use.
    let alone = if own(dir)? { CrossProcessLockConfig::SingleProcess } else { CrossProcessLockConfig::multi_process("main") };
    // By default there may be four connections per processor for each of the four databases, each with a cache of 2 MB. The system keeps the files in memory anyway.
    let place = SqliteStoreConfig::new(dir.join(store)).pool_max_size(4).cache_size(500_000).journal_size_limit(4_000_000);
    // What a person made up needs slow steps that keep others from guessing it. Ours is random, so those would only make
    // each start slower. Older sessions keep the kind they were made with.
    let place = match passphrase.strip_prefix(RANDOM) { Some(key) => place.key(Some(key.as_bytes())), None => place.passphrase(Some(passphrase)) };
    Ok(Client::builder()
        .with_room_key_recipient_strategy(if trusted { CollectStrategy::OnlyTrustedDevices } else { CollectStrategy::default() })
        .server_name_or_homeserver_url(homeserver)
        .sqlite_store_with_config_and_cache_path(place, None::<PathBuf>)
        .cross_process_store_config(alone)
        .handle_refresh_tokens()
        // Fills the search index with what was said while the app was closed.
        .with_enable_automatic_back_pagination(true)
        .with_threading_support(ThreadingSupport::Enabled { with_subscriptions: false })
        .with_encryption_settings(EncryptionSettings {
            auto_enable_cross_signing: true,
            backup_download_strategy: BackupDownloadStrategy::AfterDecryptionFailure,
            auto_enable_backups: false,
        })
        .search_index_store(SearchIndexStoreKind::EncryptedDirectory(dir.join(store).join("search"), passphrase.to_owned()))
        .user_agent(concat!("Tessera/", env!("CARGO_PKG_VERSION")))
        .build()
        .await?)
}

pub async fn prepare(dir: &Path, homeserver: &str) -> Result<Prepared> {
    private_folder(dir)?;
    let store = format!("store-{:016x}", rand::random::<u64>());
    let passphrase = format!("{RANDOM}{:032x}{:032x}", rand::random::<u128>(), rand::random::<u128>());
    let unused = Some(dir.join(&store));
    let client = match build(dir, homeserver, &store, &passphrase).await {
        Ok(client) => client,
        // The store may or may not exist yet at this point.
        Err(e) => { let _ = fs::remove_dir_all(dir.join(&store)); return Err(e.context("could not reach that homeserver")); }
    };
    Ok(Prepared { client, store, passphrase, unused })
}

impl Prepared {
    /// Writes the session where only this user can read it.
    pub fn save(&mut self, dir: &Path) -> Result<()> {
        store(dir, self.client.homeserver().as_ref(), &self.store, Secrets::of(&self.client, self.passphrase.clone())?)?;
        self.unused = None;
        Ok(())
    }
}

fn store(dir: &Path, homeserver: &str, store: &str, secrets: Secrets) -> Result<()> {
    let kept = keyring::store(store, &serde_json::to_string(&secrets)?);
    if let Err(e) = &kept { tracing::info!("no keyring, so the session goes into a private file: {e:#}"); }
    let saved = Saved { homeserver: homeserver.into(), store: store.into(), secrets: kept.is_err().then_some(secrets) };
    write_private(&file(dir), &serde_json::to_vec(&saved)?)
}

fn load(dir: &Path) -> Result<(Saved, Secrets)> {
    let mut saved: Saved = serde_json::from_slice(&fs::read(file(dir))?)?;
    let secrets = match saved.secrets.take() {
        Some(secrets) => secrets,
        None => serde_json::from_str(&keyring::load(&saved.store).context("the system keyring didn't give back this session")?)?,
    };
    Ok((saved, secrets))
}

/// Replaces the file in one step, so a crash cannot leave half a session.
fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let partial = path.with_extension("partial");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // On Windows the folder it is in belongs to this user alone.
    #[cfg(unix)] std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(&partial)?;
    out.write_all(bytes)?;
    out.sync_all()?;
    Ok(fs::rename(partial, path)?)
}

/// Removes stores that no session belongs to.
#[cfg(windows)]
fn sweep(dir: &Path, used: Option<&str>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("store-") && Some(name.as_str()) != used && let Err(e) = fs::remove_dir_all(entry.path()) { tracing::warn!("couldn't remove an old store: {e}"); }
    }
}

pub async fn restore(dir: &Path) -> Result<Option<Client>> {
    if !file(dir).exists() {
        #[cfg(windows)] sweep(dir, None);
        return Ok(None);
    }
    own(dir)?;
    let (saved, secrets) = load(dir)?;
    #[cfg(windows)] sweep(dir, Some(&saved.store));
    private_folder(dir)?;
    let client = build(dir, &saved.homeserver, &saved.store, &secrets.passphrase).await?;
    match (secrets.session, secrets.oauth) {
        (Some(session), _) => client.restore_session(session).await?,
        (_, Some(session)) => client.restore_session(session).await?,
        _ => bail!("the saved session is incomplete"),
    }
    Ok(Some(client))
}

/// Refreshed tokens replace the saved ones, otherwise the next launch fails.
pub fn update_tokens(dir: &Path, client: &Client) -> Result<()> {
    let (saved, old) = load(dir)?;
    store(dir, &saved.homeserver, &saved.store, Secrets::of(client, old.passphrase)?)
}

/// Takes a new token for the same session, so that its message keys stay useful. Without a password the browser asks.
pub async fn sign_in_again(dir: &Path, client: &Client, password: &str) -> Result<()> {
    use matrix_sdk::ruma::api::client::{session::login::v3::{LoginInfo, Password, Request}, uiaa::{MatrixUserIdentifier, UserIdentifier}};
    let (me, device) = (client.user_id().context("not signed in")?.to_owned(), client.device_id().context("not signed in")?.to_owned());
    let (saved, old) = load(dir)?;
    // It has no store, as it must not make keys for a session that has some.
    let door = Client::builder().homeserver_url(client.homeserver()).user_agent(concat!("Tessera/", env!("CARGO_PKG_VERSION"))).build().await?;
    let secrets = if password.is_empty() {
        super::account::browser(&door, false, Some(&device)).await?;
        Secrets::of(&door, old.passphrase)?
    } else {
        let mut request = Request::new(LoginInfo::Password(Password::new(UserIdentifier::Matrix(MatrixUserIdentifier::new(me.to_string())), password.to_owned())));
        request.device_id = Some(device.clone());
        let answer = door.send(request).await.context("sign-in was refused")?;
        Secrets { passphrase: old.passphrase, oauth: None, session: Some(MatrixSession { meta: SessionMeta { user_id: answer.user_id, device_id: answer.device_id }, tokens: SessionTokens { access_token: answer.access_token, refresh_token: answer.refresh_token } }) }
    };
    let meta = secrets.session.as_ref().map(|s| &s.meta).or(secrets.oauth.as_ref().map(|s| &s.user.meta)).context("not signed in")?;
    if meta.user_id != me || meta.device_id != device { let _ = door.logout().await; bail!("that was a different account"); }
    store(dir, &saved.homeserver, &saved.store, secrets)
}

/// Removes the session and the store it names; nothing else in the folder.
pub fn forget(dir: &Path) -> Result<()> {
    let saved: Saved = serde_json::from_slice(&fs::read(file(dir))?)?;
    fs::remove_file(file(dir))?;
    if saved.secrets.is_none() && let Err(e) = keyring::remove(&saved.store) { tracing::warn!("couldn't clear the keyring: {e:#}"); }
    if saved.store.starts_with("store-") && !saved.store.contains(['/', '.']) {
        match fs::remove_dir_all(dir.join(&saved.store)) {
            // Windows keeps files that something still has open. The next start finishes this.
            Err(e) if cfg!(windows) => tracing::info!("the old store goes at the next start: {e}"),
            gone => gone?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_app_uses_a_folder() {
        let dir = std::env::temp_dir().join(format!("tessera-own-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // As if another one were running.
        let other = fs::File::create(dir.join("in-use")).unwrap();
        other.try_lock().unwrap();
        assert!(own(&dir).unwrap_err().to_string().contains("already running"));
        drop(other);
        assert!(own(&dir).unwrap() && own(&dir).unwrap());
        assert!(fs::File::open(dir.join("in-use")).unwrap().try_lock().is_err());
        let _ = fs::remove_dir_all(dir);
    }
}
