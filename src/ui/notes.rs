//! Says in one sentence what several small notes in a row are about, in the words of Element.
use super::*;
use i18n::{fill, tn};

/// How many rows belong together, from the first one on. What the creator does right after making a room is one such group.
pub(super) fn run(rows: &[Row]) -> usize {
    let note = |r: &Row| match r { Row::Message(m) => m.note.as_ref().map(|n| (n.change, m.sender.clone())), _ => None };
    match rows.first().and_then(note) {
        Some((Change::Created, creator)) => rows.iter().take_while(|r| note(r).is_some_and(|(_, sender)| sender == creator)).count(),
        Some((change, _)) if change != Change::Setup => rows.iter().take_while(|r| note(r).is_some_and(|(c, _)| !matches!(c, Change::Created | Change::Setup))).count(),
        _ => 0,
    }
}

/// Joining and leaving right after each other is one thing that happened.
#[derive(Clone, Copy, PartialEq)]
enum Step { One(Change), Visit, Return }

fn steps(changes: &[Change]) -> Vec<(Step, usize)> {
    let mut out: Vec<(Step, usize)> = Vec::new();
    let mut rest = changes;
    while let [first, more @ ..] = rest {
        let step = match (first, more.first()) { (Change::Joined, Some(Change::Left)) => Step::Visit, (Change::Left, Some(Change::Joined)) => Step::Return, _ => Step::One(*first) };
        rest = if matches!(step, Step::One(_)) { more } else { &more[1..] };
        match out.last_mut() { Some((last, count)) if *last == step => *count += 1, _ => out.push((step, 1)) }
    }
    out
}

fn words(step: Step, several: bool, count: usize) -> String {
    // English mostly says the same of one and of several people, other languages don't.
    let (once, often) = match step {
        Step::Visit => (tn("joined and left", several), tn("joined and left {} times", several)),
        Step::Return => (tn("left and rejoined", several), tn("left and rejoined {} times", several)),
        Step::One(change) => match (change, several) {
            (Change::Joined, _) => (tn("joined", several), tn("joined {} times", several)),
            (Change::Left, _) => (tn("left", several), tn("left {} times", several)),
            (Change::Declined, false) => (t("rejected their invitation"), t("rejected their invitation {} times")),
            (Change::Declined, true) => (t("rejected their invitations"), t("rejected their invitations {} times")),
            (Change::Withdrawn, false) => (t("had their invitation withdrawn"), t("had their invitation withdrawn {} times")),
            (Change::Withdrawn, true) => (t("had their invitations withdrawn"), t("had their invitations withdrawn {} times")),
            (Change::Invited, false) => (t("was invited"), t("was invited {} times")),
            (Change::Invited, true) => (t("were invited"), t("were invited {} times")),
            (Change::Asked, _) => (tn("requested to join", several), tn("requested to join {} times", several)),
            (Change::LetIn, false) => (t("was granted access"), t("was granted access {} times")),
            (Change::LetIn, true) => (t("were granted access"), t("were granted access {} times")),
            (Change::Retracted, false) => (t("cancelled their request to join"), t("cancelled their request to join {} times")),
            (Change::Retracted, true) => (t("cancelled their requests to join"), t("cancelled their requests to join {} times")),
            (Change::Denied, false) => (t("had their request to join rejected"), t("had their request to join rejected {} times")),
            (Change::Denied, true) => (t("had their requests to join rejected"), t("had their requests to join rejected {} times")),
            (Change::Banned, false) => (t("was banned"), t("was banned {} times")),
            (Change::Banned, true) => (t("were banned"), t("were banned {} times")),
            (Change::Unbanned, false) => (t("was unbanned"), t("was unbanned {} times")),
            (Change::Unbanned, true) => (t("were unbanned"), t("were unbanned {} times")),
            (Change::Removed, false) => (t("was removed"), t("was removed {} times")),
            (Change::Removed, true) => (t("were removed"), t("were removed {} times")),
            (Change::Name, _) => (tn("changed their name", several), tn("changed their name {} times", several)),
            (Change::Picture, _) => (tn("changed their profile picture", several), tn("changed their profile picture {} times", several)),
            (Change::Nothing | Change::Created | Change::Setup, _) => (tn("made no changes", several), tn("made no changes {} times", several)),
            (Change::Pins, _) => (tn("changed the pinned messages for the room", several), tn("changed the pinned messages for the room {} times", several)),
            (Change::Hidden, _) => (tn("sent a hidden message", several), tn("sent {} hidden messages", several)),
        },
    };
    if count == 1 { once.to_owned() } else { fill(often, &[&count.to_string()]) }
}

/// The people it is about, each of them once, and the sentence. `pair` is a conversation of two.
pub(super) fn told<'a>(notes: &[&'a Message], pair: bool) -> (Vec<&'a Note>, String) {
    if let Some(first) = notes.first() && let Some(note) = first.note.as_deref().filter(|n| n.change == Change::Created) {
        return (vec![note], if pair { tf("{} created this DM.", &[&note.name]) } else { tf("{} created and configured the room.", &[&note.name]) });
    }
    let mut people: Vec<(&Note, Vec<Change>)> = Vec::new();
    for note in notes.iter().filter_map(|m| m.note.as_deref()) {
        match people.iter_mut().find(|p| p.0.user == note.user) { Some(p) => p.1.push(note.change), None => people.push((note, vec![note.change])) }
    }
    // Whoever did the same is named together.
    let mut groups: Vec<(&str, usize, &[Change])> = Vec::new();
    for (note, changes) in &people {
        match groups.iter_mut().find(|g| g.2 == &changes[..]) { Some(g) => g.1 += 1, None => groups.push((&note.name, 1, changes)) }
    }
    let said = groups.iter().map(|(name, count, changes)| {
        let who = match count { 1 => (*name).to_owned(), 2 => tf("{} and one other", &[name]), _ => tf("{} and {} others", &[name, &(count - 1).to_string()]) };
        let mut parts: Vec<String> = steps(changes).into_iter().map(|(step, times)| words(step, *count > 1, times)).collect();
        let last = parts.pop().unwrap_or_default();
        format!("{who} {}", if parts.is_empty() { last } else { tf("{} and {}", &[&parts.join(", "), &last]) })
    }).collect::<Vec<_>>().join(", ");
    (people.into_iter().map(|p| p.0).collect(), said)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(sender: &str, who: &str, change: Change) -> Row {
        Row::Message(Box::new(Message { sender: format!("@{sender}:x"), note: Some(Box::new(Note { change, user: format!("@{who}:x"), name: who.into(), avatar: None })), ..Message::default() }))
    }
    fn say(rows: &[Row]) -> String {
        let notes: Vec<&Message> = rows.iter().filter_map(|r| if let Row::Message(m) = r { Some(&**m) } else { None }).collect();
        told(&notes, false).1
    }

    #[test]
    fn the_same_is_said_once() {
        let own = |who: &str, change| note(who, who, change);
        assert_eq!(say(&[own("Ada", Change::Joined), own("Ben", Change::Joined)]), "Ada and one other joined");
        assert_eq!(say(&["Ada", "Ben", "Cleo", "Dan"].map(|w| own(w, Change::Joined))), "Ada and 3 others joined");
        assert_eq!(say(&[own("Ada", Change::Joined), own("Ada", Change::Left), own("Ada", Change::Joined), own("Ada", Change::Left), own("Ada", Change::Name)]), "Ada joined and left 2 times and changed their name");
        assert_eq!(say(&[own("Ada", Change::Left), own("Ada", Change::Joined), own("Ada", Change::Picture), own("Ada", Change::Name)]), "Ada left and rejoined, changed their profile picture and changed their name");
        // Whoever was invited matters, not who invited them.
        assert_eq!(say(&[note("Ada", "Ben", Change::Invited), note("Ada", "Cleo", Change::Invited), own("Ben", Change::Joined), note("Ada", "Dan", Change::Banned)]), "Ben was invited and joined, Cleo was invited, Dan was banned");
        assert_eq!(say(&[own("Ada", Change::Hidden), own("Ada", Change::Hidden), own("Ada", Change::Hidden)]), "Ada sent 3 hidden messages");
    }

    #[test]
    fn only_what_belongs_together_is_put_together() {
        let made = [note("Ada", "Ada", Change::Created), note("Ada", "Ada", Change::Joined), note("Ada", "Ada", Change::Setup), note("Ada", "Ben", Change::Invited), note("Ben", "Ben", Change::Joined)];
        assert_eq!((run(&made), say(&made[..4]).as_str()), (4, "Ada created and configured the room."));
        // A new name or topic of the room stands by itself, and so does everything that is no note.
        assert_eq!(run(&[note("Ada", "Ada", Change::Setup), note("Ada", "Ben", Change::Invited)]), 0);
        assert_eq!(run(&[note("Ada", "Ben", Change::Invited), note("Ben", "Ben", Change::Joined), note("Ada", "Ada", Change::Setup)]), 2);
        assert_eq!(run(&[Row::Message(Box::default())]), 0);
        assert_eq!(run(&[note("Ada", "Ben", Change::Invited), Row::Day(1), note("Ben", "Ben", Change::Joined)]), 1);
    }
}
