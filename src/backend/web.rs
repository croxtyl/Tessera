//! The few things that come from somewhere else than the user's own server, and only when the user asked for them.
use anyhow::{Context, Result, bail};
use std::time::Duration;

/// Nothing that is fetched here is larger.
const MOST: usize = 1 << 20;

async fn fetch(address: &str) -> Result<String> {
    if !address.starts_with("https://") { bail!("only https addresses can be used"); }
    let client = reqwest::Client::builder().https_only(true).timeout(Duration::from_secs(20)).user_agent("Tessera").build()?;
    let mut answer = client.get(address).send().await?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(part) = answer.chunk().await? { bytes.extend_from_slice(&part); if bytes.len() > MOST { bail!("that file is too large"); } }
    Ok(String::from_utf8(bytes)?)
}

pub(super) async fn theme(address: &str) -> Result<String> {
    let text = fetch(address).await.context("couldn't fetch the theme")?;
    if crate::ui::theme::read(&text).is_none() { bail!("there is no theme at that address"); }
    Ok(text)
}

fn numbers(version: &str) -> Vec<u32> { version.trim().trim_start_matches('v').split(['.', '-', '+']).map_while(|n| n.parse().ok()).collect() }

/// The number of the newest release and its page, if it is newer than this one.
pub(super) async fn newer() -> Result<Option<(String, String)>> {
    let home = env!("CARGO_PKG_REPOSITORY");
    let place = home.strip_prefix("https://github.com/").context("releases are only looked up on GitHub")?;
    let answer: serde_json::Value = serde_json::from_str(&fetch(&format!("https://api.github.com/repos/{place}/releases/latest")).await?)?;
    let version = answer["tag_name"].as_str().context("the answer has no version")?.trim_start_matches('v').to_owned();
    // The page is put together here, so the answer can't lead elsewhere.
    Ok((numbers(&version) > numbers(env!("CARGO_PKG_VERSION"))).then(|| (version, format!("{home}/releases/latest"))))
}

#[cfg(test)]
mod tests {
    use super::numbers;

    #[test]
    fn versions_are_compared_by_number() {
        assert!(numbers("v0.10.0") > numbers("0.9.4") && numbers("1.0") > numbers("0.99.99") && numbers("0.1.0") == numbers("v0.1.0-beta"));
        assert!(numbers("latest") < numbers("0.0.1"));
    }
}
