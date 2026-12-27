//! Links that lead to people, rooms and messages in Matrix.
use matrix_sdk::ruma::matrix_uri::{MatrixId, MatrixToUri, MatrixUri};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target { Person(String), Room(String), Message { room: String, event_id: String } }

pub fn target(link: &str) -> Option<Target> {
    let id = match MatrixToUri::parse(link) { Ok(uri) => uri.id().clone(), Err(_) => MatrixUri::parse(link).ok()?.id().clone() };
    Some(match id {
        MatrixId::User(user) => Target::Person(user.to_string()),
        MatrixId::Room(id) => Target::Room(id.to_string()),
        MatrixId::RoomAlias(alias) => Target::Room(alias.to_string()),
        MatrixId::Event(room, event) => Target::Message { room: room.to_string(), event_id: event.to_string() },
        _ => return None,
    })
}

/// Links open other programs, so only harmless kinds are followed.
pub fn safe(link: &str) -> bool {
    let link = link.to_ascii_lowercase();
    ["https://", "http://", "mailto:", "matrix:"].iter().any(|s| link.len() > s.len() && link.starts_with(s))
}

/// The names in links to people, and whom they stand for.
pub fn people(text: &str) -> Vec<(String, String)> {
    text.match_indices("](https://matrix.to/#/@").filter_map(|(at, mark)| {
        let name = &text[text[..at].rfind('[')? + 1..at];
        let id = &text[at + mark.len() - 1..];
        Some((name.to_owned(), id[..id.find(')')?].to_owned()))
    }).collect()
}

/// How a small picture in a text starts.
pub const EMOJI: &str = "<img data-mx-emoticon ";

/// A small picture from a pack, as it goes into formatted text.
pub fn emoji(code: &str, source: &str) -> String {
    let safe = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    format!("{EMOJI}height=\"32\" src=\"{}\" alt=\"{1}\" title=\"{1}\">", safe(source), safe(code))
}

/// The small pictures in a text: what is typed for them, and where they are.
pub fn emojis(text: &str) -> Vec<(String, String)> {
    text.split(EMOJI).skip(1).filter_map(|rest| {
        let of = |name: &str| rest.split_once(&format!("{name}=\""))?.1.split('"').next().map(|v| v.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"));
        Some((of("alt")?, of("src")?))
    }).collect()
}

/// Replaces links to people with their names and small pictures with their codes, as others see the text.
pub fn readable(text: &str) -> String {
    let mut text = text.to_owned();
    for (code, source) in emojis(&text.clone()) { text = text.replacen(&emoji(&code, &source), &code, 1); }
    named(&text)
}

fn named(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find("](https://matrix.to/#/@") {
        let Some(open) = rest[..at].rfind('[') else { out.push_str(&rest[..at + 1]); rest = &rest[at + 1..]; continue };
        let Some(close) = rest[at..].find(')') else { break };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..at]);
        rest = &rest[at + close + 1..];
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_links_lead_somewhere() {
        assert_eq!(target("https://matrix.to/#/@ada:x.org"), Some(Target::Person("@ada:x.org".into())));
        assert_eq!(target("https://matrix.to/#/%23tea:x.org?via=x.org"), Some(Target::Room("#tea:x.org".into())));
        assert_eq!(target("https://matrix.to/#/!a:x.org/$b"), Some(Target::Message { room: "!a:x.org".into(), event_id: "$b".into() }));
        assert_eq!(target("matrix:u/ada:x.org?action=chat"), Some(Target::Person("@ada:x.org".into())));
        assert_eq!(target("https://example.org"), None);
    }

    #[test]
    fn small_pictures_survive_a_draft() {
        let text = format!("hi {}!", emoji(":a\"b:", "mxc://x/y"));
        assert_eq!(emojis(&text), [(":a\"b:".to_owned(), "mxc://x/y".to_owned())]);
        assert_eq!(readable(&text), "hi :a\"b:!");
    }

    #[test]
    fn names_replace_links() {
        assert_eq!(readable("hi [Ada B](https://matrix.to/#/@ada:x), see [this](https://e.org)"), "hi Ada B, see [this](https://e.org)");
        assert_eq!(people("hi [Ada B](https://matrix.to/#/@ada:x), see [this](https://e.org)"), [("Ada B".to_owned(), "@ada:x".to_owned())]);
        assert!(people("](https://matrix.to/#/@a [x](https://matrix.to/#/@b").is_empty());
        assert_eq!(readable("odd ](https://matrix.to/#/@a [x](https://matrix.to/#/@b"), "odd ](https://matrix.to/#/@a [x](https://matrix.to/#/@b");
    }
}
