//! Texts in the user's language. English is the key, so a missing translation
//! shows up as English instead of failing.
use std::{collections::HashMap, sync::{LazyLock, RwLock}};

pub const LANGUAGES: [(&str, &str); 5] = [("en", "English"), ("de", "Deutsch"), ("es", "Español"), ("fr", "Français"), ("pl", "Polski")];

// Looked at for every text in every picture, and never filled by strangers.
type Table = HashMap<&'static str, &'static str, rustc_hash::FxBuildHasher>;
fn table(text: &'static str) -> Table { text.lines().filter_map(|l| l.split_once('\t')).collect() }
/// Each is only read once it is wanted.
static TABLES: [(&str, LazyLock<Table>); 4] = [
    ("de", LazyLock::new(|| table(include_str!("../lang/de.tsv")))), ("es", LazyLock::new(|| table(include_str!("../lang/es.tsv")))),
    ("fr", LazyLock::new(|| table(include_str!("../lang/fr.tsv")))), ("pl", LazyLock::new(|| table(include_str!("../lang/pl.tsv")))),
];
static CURRENT: RwLock<Option<&'static Table>> = RwLock::new(None);
static LOCALE: RwLock<chrono::Locale> = RwLock::new(chrono::Locale::en_GB);

/// The system's language, like `de_DE`.
pub fn system() -> String {
    let told = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|v| !v.is_empty()));
    #[cfg(windows)]
    let told = told.or_else(sys_locale::get_locale);
    told.unwrap_or_default().split('.').next().unwrap_or_default().replace('-', "_")
}

/// `code` may be empty, which takes the system's language.
pub fn set(code: &str) {
    let code = if code.is_empty() { system().split('_').next().unwrap_or_default().to_owned() } else { code.to_owned() };
    // English needs none.
    let table = TABLES.iter().find(|t| t.0 == code).map(|t| &*t.1);
    *CURRENT.write().unwrap() = table;
    *LOCALE.write().unwrap() = match code.as_str() { "de" => chrono::Locale::de_DE, "es" => chrono::Locale::es_ES, "fr" => chrono::Locale::fr_FR, "pl" => chrono::Locale::pl_PL, _ => chrono::Locale::en_GB };
}

/// For the names of days and months.
pub fn locale() -> chrono::Locale { *LOCALE.read().unwrap() }

pub fn t(text: &'static str) -> &'static str { CURRENT.read().unwrap().and_then(|table| table.get(text).copied()).unwrap_or(text) }

/// Fills in `{}` one after the other. Arguments are never searched for more.
pub fn tf(text: &'static str, with: &[&str]) -> String { fill(t(text), with) }

/// As [`t`], for what other languages say differently of several people. There, ` (several)` follows the text in the tables.
pub fn tn(text: &'static str, several: bool) -> &'static str {
    let table = *CURRENT.read().unwrap();
    table.filter(|_| several).and_then(|table| table.get(format!("{text} (several)").as_str()).copied()).unwrap_or_else(|| t(text))
}

pub fn fill(text: &str, with: &[&str]) -> String {
    let mut parts = text.split("{}");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for (i, part) in parts.enumerate() { out += with.get(i).copied().unwrap_or_default(); out += part; }
    out
}

/// A message from the backend, whose parts are joined by colons. The parts that are known are translated.
pub fn said(text: &str) -> String {
    let table = *CURRENT.read().unwrap();
    let Some(table) = table else { return text.to_owned() };
    if let Some(whole) = table.get(text) { return (*whole).to_owned(); }
    text.split(": ").map(|part| table.get(part).copied().unwrap_or(part)).collect::<Vec<_>>().join(": ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translations_fit_their_originals() {
        for (code, table) in TABLES.iter() {
            assert!(!table.is_empty(), "{code}");
            for (from, to) in table.iter() { assert_eq!(from.matches("{}").count(), to.matches("{}").count(), "{code}: {from}"); assert!(!to.trim().is_empty(), "{code}: {from}"); }
        }
    }

    /// Reads the program's own source, so that no text is forgotten.
    #[test]
    fn every_text_is_translated() {
        fn files(dir: &std::path::Path, out: &mut Vec<String>) { for entry in std::fs::read_dir(dir).unwrap() { let path = entry.unwrap().path(); if path.is_dir() { files(&path, out); } else { out.push(std::fs::read_to_string(path).unwrap()); } } }
        let mut all = Vec::new();
        files(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        let mut missing = std::collections::BTreeSet::new();
        for source in &all {
            let source = source.split("mod tests {").next().unwrap();
            for start in ["t(\"", "tf(\"", "tn(\""] { for (at, _) in source.match_indices(start) {
                // Not the end of another function's name.
                if source[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') { continue; }
                let rest = &source[at + start.len()..];
                let end = rest.char_indices().find(|(i, c)| *c == '"' && !rest[..*i].ends_with('\\')).unwrap().0;
                let text = rest[..end].replace("\\\"", "\"").replace("\\\\", "\\");
                let several = (start == "tn(\"").then(|| format!("{text} (several)"));
                for (code, table) in TABLES.iter() { for text in [Some(&text), several.as_ref()].into_iter().flatten() { if !table.contains_key(text.as_str()) { missing.insert(format!("{code}: {text}")); } } }
            } }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn arguments_are_not_templates() { assert_eq!(tf("{} invited {}", &["{}", "b"]), "{} invited b"); }
}
