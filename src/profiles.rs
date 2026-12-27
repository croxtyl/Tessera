//! Several accounts next to each other. Each one runs as its own program with its own folder, so that nothing of
//! one can end up in the other.
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

const MAIN: &str = "tessera";

fn home() -> Option<PathBuf> { directories::ProjectDirs::from("", "", MAIN).map(|d| d.data_dir().to_owned()) }

/// Names go into paths, so only plain ones will do.
pub fn plain(name: &str) -> bool { !name.is_empty() && name.len() <= 32 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') }

/// The main folder of the app has the others beside it. On Windows its name is one level further up.
fn beside(home: &Path, name: &str) -> Option<PathBuf> {
    Some(if home.file_name()? == MAIN { home.with_file_name(format!("{MAIN}-{name}")) } else { let last = home.file_name()?; home.parent()?.with_file_name(format!("{MAIN}-{name}")).join(last) })
}

pub fn folder(name: &str) -> Option<PathBuf> { if plain(name) { beside(&home()?, name) } else { None } }

/// The one that is running here; empty for the main one.
pub fn current() -> String {
    let dir = crate::backend::session::data_dir().unwrap_or_default();
    names().into_iter().find(|n| folder(n).is_some_and(|f| f == dir)).unwrap_or_default()
}

/// Every profile that was opened before, without the main one.
pub fn names() -> Vec<String> {
    let Some(home) = home() else { return Vec::new() };
    let above = if home.file_name().is_some_and(|n| n == MAIN) { home.parent() } else { home.parent().and_then(Path::parent) };
    let mut found: Vec<String> = above.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten()
        .filter_map(|e| Some(e.file_name().to_str()?.strip_prefix(MAIN)?.strip_prefix('-')?.to_owned())).filter(|n| plain(n)).collect();
    found.sort();
    found
}

/// Opens it in a window of its own, or brings that window to the front.
pub fn open(name: &str) -> Result<()> {
    let mut program = std::process::Command::new(std::env::current_exe()?);
    program.env_remove("TESSERA_DATA_DIR");
    if !name.is_empty() { folder(name).context("that name can't be used")?; program.args(["--profile", name]); }
    let mut child = program.spawn()?;
    // Collected at its end, or it would stay in the list of programs.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_lie_next_to_each_other() {
        assert_eq!(beside(Path::new("/home/a/.local/share/tessera"), "work").unwrap(), Path::new("/home/a/.local/share/tessera-work"));
        assert_eq!(beside(Path::new("/users/a/tessera/data"), "work").unwrap(), Path::new("/users/a/tessera-work/data"));
        assert!(plain("work_2") && !plain("../x") && !plain("") && !plain("a b"));
    }
}
