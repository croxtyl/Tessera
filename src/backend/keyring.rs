//! Secrets in the keyring of the desktop (GNOME Keyring, KWallet and others) or of Windows.
#[cfg(not(windows))] pub use linux::*;
#[cfg(windows)] pub use windows::*;

/// Another computer couldn't open what a portable copy left in the keyring of this one.
fn off() -> bool { std::env::var_os("TESSERA_NO_KEYRING").is_some() || crate::profiles::portable().is_some() }

#[cfg(not(windows))]
mod linux {
    use anyhow::{Context, Result, bail};
    use secret_service::{EncryptionType, blocking::SecretService};
    use std::collections::HashMap;

    /// The library runs its own executor, so it gets a thread without ours.
    fn apart<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
        if super::off() { bail!("turned off"); }
        std::thread::scope(|s| s.spawn(work).join().map_err(|_| anyhow::anyhow!("the keyring failed"))?)
    }

    fn labels(name: &str) -> HashMap<&str, &str> { HashMap::from([("application", "tessera"), ("session", name)]) }

    pub fn store(name: &str, secret: &str) -> Result<()> {
        apart(|| {
            let service = SecretService::connect(EncryptionType::Dh)?;
            let place = service.get_default_collection()?;
            place.ensure_unlocked()?;
            place.create_item("Tessera session", labels(name), secret.as_bytes(), true, "application/json")?;
            Ok(())
        })
    }

    pub fn load(name: &str) -> Result<String> {
        apart(|| {
            let service = SecretService::connect(EncryptionType::Dh)?;
            let place = service.get_default_collection()?;
            place.ensure_unlocked()?;
            let item = place.search_items(labels(name))?.into_iter().next().context("nothing is stored for it")?;
            Ok(String::from_utf8(item.get_secret()?)?)
        })
    }

    pub fn remove(name: &str) -> Result<()> {
        apart(|| {
            let service = SecretService::connect(EncryptionType::Dh)?;
            for item in service.get_default_collection()?.search_items(labels(name))? { item.delete()?; }
            Ok(())
        })
    }
}

#[cfg(windows)]
mod windows {
    use anyhow::{Result, bail};

    /// Windows takes 2.5 KB at most. What is larger goes into the private file, as without a keyring.
    fn entry(name: &str) -> Result<keyring::Entry> {
        if super::off() { bail!("turned off"); }
        Ok(keyring::Entry::new("Tessera", name)?)
    }

    pub fn store(name: &str, secret: &str) -> Result<()> { Ok(entry(name)?.set_secret(secret.as_bytes())?) }
    pub fn load(name: &str) -> Result<String> { Ok(String::from_utf8(entry(name)?.get_secret()?)?) }
    pub fn remove(name: &str) -> Result<()> { Ok(entry(name)?.delete_credential()?) }
}

#[cfg(test)]
mod tests {
    /// Run it in a D-Bus session of its own, or it writes to your real keyring.
    #[test]
    #[ignore = "needs an unlocked keyring"]
    fn secrets_come_back_until_removed() {
        let name = format!("test-{}", std::process::id());
        super::store(&name, "first").unwrap();
        super::store(&name, "second").unwrap();
        assert_eq!(super::load(&name).unwrap(), "second");
        super::remove(&name).unwrap();
        assert!(super::load(&name).is_err());
    }
}
