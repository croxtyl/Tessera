//! Spell checking with the Hunspell dictionaries installed on the system.
use std::{collections::HashMap, path::PathBuf, sync::{Arc, Mutex}};

#[derive(Clone)]
enum Loaded { Working, Ready(Arc<spellbook::Dictionary>), Missing }

/// Dictionaries are large, so one is read only once it is needed, elsewhere.
#[derive(Clone, Default)]
pub struct Spelling { books: Arc<Mutex<HashMap<String, Loaded>>>, known: HashMap<String, bool> }

fn folders() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = ["/usr/share/hunspell", "/usr/share/myspell", "/usr/share/myspell/dicts"].map(PathBuf::from).to_vec();
    if let Ok(dir) = crate::backend::session::data_dir() { found.insert(0, dir.join("dictionaries")); }
    found
}

/// Names of the dictionaries that are installed, like `en_GB`.
pub fn installed() -> Vec<String> {
    let mut names: Vec<String> = folders().iter().filter_map(|f| f.read_dir().ok()).flatten().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "dic") && p.with_extension("aff").exists())
        .filter_map(|p| Some(p.file_stem()?.to_str()?.to_owned())).collect();
    names.sort();
    names.dedup();
    names
}

/// The chosen dictionary, or the one that suits the system's language.
pub fn choice(chosen: &str) -> Option<String> {
    let all = installed();
    if !chosen.is_empty() { return all.into_iter().find(|n| n == chosen); }
    let system = crate::i18n::system();
    let language = system.split('_').next().unwrap_or_default().to_owned();
    all.iter().find(|n| **n == system).or_else(|| all.iter().find(|n| !language.is_empty() && n.split(['_', '-']).next() == Some(&language))).cloned()
}

fn read(name: &str) -> Option<spellbook::Dictionary> {
    let base = folders().into_iter().map(|f| f.join(name)).find(|b| b.with_extension("dic").exists())?;
    let text = |end: &str| {
        let bytes = std::fs::read(base.with_extension(end)).ok()?;
        // Older dictionaries use one byte per letter.
        Some(String::from_utf8(bytes).unwrap_or_else(|e| e.into_bytes().iter().map(|b| char::from(*b)).collect()))
    };
    spellbook::Dictionary::new(&text("aff")?, &text("dic")?).inspect_err(|e| tracing::warn!("dictionary {name} is unusable: {e}")).ok()
}

impl Spelling {
    fn book(&self, name: &str, ready: impl FnOnce() + Send + 'static) -> Option<Arc<spellbook::Dictionary>> {
        match self.books.lock().unwrap().get(name) { Some(Loaded::Ready(book)) => return Some(book.clone()), Some(_) => return None, None => {} }
        self.books.lock().unwrap().insert(name.into(), Loaded::Working);
        let (books, name) = (self.books.clone(), name.to_owned());
        std::thread::spawn(move || {
            let found = read(&name).map_or(Loaded::Missing, |b| Loaded::Ready(Arc::new(b)));
            books.lock().unwrap().insert(name, found);
            ready();
        });
        None
    }

    /// Byte ranges of words that look wrong. Empty until the dictionary is read.
    pub fn check(&mut self, name: &str, text: &str, ready: impl FnOnce() + Send + 'static) -> Vec<std::ops::Range<usize>> {
        let Some(book) = self.book(name, ready) else { return Vec::new() };
        if self.known.len() > 5000 { self.known.clear(); }
        words(text).into_iter().filter(|r| { let word = &text[r.clone()]; !*self.known.entry(word.to_owned()).or_insert_with(|| book.check(word)) }).collect()
    }

    pub fn suggest(&self, name: &str, word: &str) -> Vec<String> {
        let Some(book) = self.book(name, || {}) else { return Vec::new() };
        let mut out = Vec::new();
        book.suggest(word, &mut out);
        out.truncate(5);
        out
    }

    /// Accepts a word until the app is closed.
    pub fn accept(&mut self, word: &str) { self.known.insert(word.into(), true); }
}

/// Leaves out addresses, commands, numbers and code.
fn words(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let mut code = false;
    for part in text.split_inclusive(char::is_whitespace) {
        let start = part.as_ptr() as usize - text.as_ptr() as usize;
        let ticks = part.matches('`').count();
        let skip = code || ticks > 0 || part.contains("://") || part.contains('@') || part.starts_with(['/', ':', '#', '!']);
        if ticks % 2 == 1 { code = !code; }
        if skip { continue; }
        let mut from = None;
        for (i, c) in part.char_indices().chain([(part.len(), ' ')]) {
            let inside = c.is_alphabetic() || (from.is_some() && matches!(c, '\'' | '’') && part[i + c.len_utf8()..].starts_with(char::is_alphabetic));
            match (inside, from) { (true, None) => from = Some(i), (false, Some(f)) => { found.push(start + f..start + i); from = None; } _ => {} }
        }
    }
    // The “nd” of “42nd” is no word, nor are parts of names like “x86”.
    found.retain(|r| text[r.clone()].chars().count() > 1 && !text[..r.start].ends_with(char::is_numeric) && !text[r.end..].starts_with(char::is_numeric));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_are_checked() {
        let text = "Don't chekc https://exampel.org @adda:x `cdoe here` 42nd /comand día";
        assert_eq!(words(text).into_iter().map(|r| &text[r]).collect::<Vec<_>>(), ["Don't", "chekc", "día"]);
    }

    #[test]
    fn a_dictionary_finds_and_fixes_mistakes() {
        let spelling = Spelling::default();
        let book = spellbook::Dictionary::new("SET UTF-8\nTRY abcdefghijklmnopqrstuvwxyz\n", "3\ngarden\nplants\nbeans\n").unwrap();
        spelling.books.lock().unwrap().insert("xx".into(), Loaded::Ready(Arc::new(book)));
        let mut spelling = spelling;
        let text = "garden plnats beans";
        assert_eq!(spelling.check("xx", text, || {}).into_iter().map(|r| &text[r]).collect::<Vec<_>>(), ["plnats"]);
        assert!(spelling.suggest("xx", "plnats").contains(&"plants".to_owned()));
        spelling.accept("plnats");
        assert!(spelling.check("xx", text, || {}).is_empty());
    }

    /// Set `TESSERA_DATA_DIR` to a folder with `dictionaries/en_US.dic` and `.aff`.
    #[test]
    #[ignore = "needs an American English dictionary"]
    fn a_real_dictionary_works() {
        let mut spelling = Spelling::default();
        assert_eq!(choice("en_US").as_deref(), Some("en_US"));
        let mut wrong = |text: &str| {
            let begun = std::time::Instant::now();
            while spelling.book("en_US", || {}).is_none() { assert!(begun.elapsed().as_secs() < 20, "it wasn't read"); std::thread::sleep(std::time::Duration::from_millis(20)); }
            spelling.check("en_US", text, || {}).into_iter().map(|r| text[r].to_owned()).collect::<Vec<_>>()
        };
        assert!(wrong("We don't know, they\u{2019}re on the 42nd floor. London's colors are GREAT, isn\u{2019}t it?").is_empty(), "{:?}", wrong("We don't know, they\u{2019}re on the 42nd floor. London's colors are GREAT, isn\u{2019}t it?"));
        assert_eq!(wrong("I recieve teh mesage"), ["recieve", "teh", "mesage"]);
        assert!(spelling.suggest("en_US", "recieve").contains(&"receive".to_owned()));
    }
}
