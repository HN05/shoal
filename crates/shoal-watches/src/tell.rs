//! The text that tells a space what its watches saw.
use std::collections::HashMap;

use shoal_selectors::{Entities, Path, Query};

use crate::facts::FactChange;
use crate::identity::Identity;
use crate::observe::Access;
use crate::records::{Heard, StoredChange, What};

const MAX_ENTITIES: usize = 30;
const MAX_LINES: usize = 12;
const MAX_LINE_BYTES: usize = 500;
const MAX_BYTES: usize = 8 * 1024;
/// Entities shown with their state though nothing tells that they changed.
/// Beyond as many, one line names them all.
const MAX_UNSEEN: usize = 5;
/// A fact that went through more values shows only its first and its last.
const MAX_VALUES: usize = 5;

/// What waits for a space.
pub(crate) struct Untold<'a> {
    /// The oldest first.
    pub(crate) changes: &'a [&'a StoredChange],
    /// Older ones that were left out.
    pub(crate) dropped: u64,
    /// Whether the space was done meanwhile.
    pub(crate) catching_up: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Told {
    pub(crate) message: String,
    /// The changes it settles, by number. One of an entity whose access
    /// nothing could decide waits.
    pub(crate) changes: Vec<i64>,
}

/// Tell `untold` as one message, without anything of an entity that
/// `access` no longer lets the space read. None where nothing can be told.
pub(crate) fn tell(untold: &Untold<'_>, access: impl Fn(&Identity) -> Access) -> Option<Told> {
    let decided: Vec<(&StoredChange, Access)> = (untold.changes.iter())
        .map(|change| (*change, access(&change.heard.identity)))
        .filter(|(_, access)| *access != Access::Unknown)
        .collect();
    let hidden = |(change, access): &(&StoredChange, Access)| {
        *access == Access::Refused || change.heard.what == What::AccessLost
    };
    let readable = (decided.iter())
        .filter(|told| !hidden(told))
        .map(|(change, _)| *change);
    let (unseen, mut entities): (Vec<_>, Vec<_>) =
        (by_entity(distinct(readable)).into_iter()).partition(|entity| !entity.changed);
    let unseen = match unseen.len() <= MAX_UNSEEN {
        true => {
            entities.extend(unseen);
            Vec::new()
        }
        false => unseen,
    };
    let mut unreadable: Vec<&Identity> = Vec::new();
    for (change, _) in decided.iter().filter(|told| hidden(told)) {
        if !unreadable.contains(&&change.heard.identity) {
            unreadable.push(&change.heard.identity);
        }
    }
    if decided.is_empty() && untold.dropped == 0 {
        return None;
    }
    let mut message = match untold.catching_up {
        true => "What your saved watches saw while this space was done or removed:".to_owned(),
        false => "Your saved watches saw changes:".to_owned(),
    };
    let mut shown = 0;
    for entity in entities.iter().take(MAX_ENTITIES) {
        let block = entity.block();
        if shown > 0 && message.len() + block.len() > MAX_BYTES {
            break;
        }
        message.push_str(&block);
        shown += 1;
    }
    let mut notes = Vec::new();
    match entities.len() - shown {
        0 => {}
        1 => notes.push("1 more entity changed.".to_owned()),
        more => notes.push(format!("{more} more entities changed.")),
    }
    if !unseen.is_empty() {
        let mut names: Vec<String> = (unseen.iter().take(MAX_ENTITIES))
            .map(|entity| entity.latest.selector.to_string())
            .collect();
        if unseen.len() > MAX_ENTITIES {
            names.push(format!("{} more", unseen.len() - MAX_ENTITIES));
        }
        notes.push(format!(
            "Shoal may have missed changes of these, which look the same: {}.",
            names.join(", ")
        ));
    }
    if untold.dropped > 0 {
        notes.push(format!(
            "{} older changes were left out, as too many waited.",
            untold.dropped
        ));
    }
    match unreadable.len() {
        0 => {}
        1 => notes.push("You can no longer read 1 entity they followed.".to_owned()),
        many => notes.push(format!(
            "You can no longer read {many} entities they followed."
        )),
    }
    for note in notes {
        message.push('\n');
        message.push_str(&note);
    }
    Some(Told {
        message,
        changes: (decided.iter()).map(|(change, _)| change.number).collect(),
    })
}

/// Without what overlapping watches each saw. The watches that follow an
/// entity see its changes in one order, so a change is new only once its
/// own watch saw it more often than those told.
fn distinct<'a>(
    changes: impl Iterator<Item = &'a StoredChange>,
) -> impl Iterator<Item = &'a StoredChange> {
    type Same<'a> = (String, &'a What, Option<&'a Path>);
    let mut told: HashMap<Same<'a>, usize> = HashMap::new();
    let mut seen: HashMap<(&'a Path, Same<'a>), usize> = HashMap::new();
    changes.filter(move |change| {
        let Heard { identity, what, .. } = &change.heard;
        // Each watch has its own members.
        let set = matches!(what, What::Added { .. } | What::Removed).then_some(&change.path);
        let same: Same<'a> = (identity.to_string(), what, set);
        let seen = seen.entry((&change.path, same.clone())).or_default();
        *seen += 1;
        let told = told.entry(same).or_default();
        let new = *seen > *told;
        *told = (*told).max(*seen);
        new
    })
}

struct Entity<'a> {
    latest: &'a Heard,
    lines: Vec<Entry<'a>>,
    /// Whether a line tells of a change, rather than of a gap.
    changed: bool,
}

enum Entry<'a> {
    Text(String),
    /// The values a fact went through, the oldest first.
    Values {
        fact: &'a str,
        values: Vec<Option<&'a str>>,
    },
}

/// In the order each first changed.
fn by_entity<'a>(changes: impl Iterator<Item = &'a StoredChange>) -> Vec<Entity<'a>> {
    let mut entities: Vec<Entity<'a>> = Vec::new();
    for change in changes {
        let heard = &change.heard;
        let at = (entities.iter()).position(|entity| entity.latest.identity == heard.identity);
        let entity = match at {
            Some(at) => &mut entities[at],
            None => {
                entities.push(Entity {
                    latest: heard,
                    lines: Vec::new(),
                    changed: false,
                });
                entities.last_mut().expect("one was pushed")
            }
        };
        entity.latest = heard;
        entity.add(change);
    }
    entities
}

impl<'a> Entity<'a> {
    fn add(&mut self, change: &'a StoredChange) {
        self.changed |= !matches!(change.heard.what, What::Gap { .. });
        let line = match &change.heard.what {
            What::Fact(change) => return self.add_fact(change),
            What::Added { state } if state.is_empty() => format!("now in {}", change.path),
            What::Added { state } => format!("now in {}: {state}", change.path),
            What::Removed if names_one(&change.path) => "gone".to_owned(),
            What::Removed => format!("no longer in {}", change.path),
            What::Event { text } => text.clone(),
            What::Gap { now } if now.is_empty() => "Shoal may have missed changes".to_owned(),
            What::Gap { now } => format!("Shoal may have missed changes; now {now}"),
            // Nothing of it is told.
            What::AccessLost => return,
        };
        self.lines.push(Entry::Text(line));
    }

    fn add_fact(&mut self, change: &'a FactChange) {
        let (from, to) = (change.from.as_deref(), change.to.as_deref());
        for line in &mut self.lines {
            if let Entry::Values { fact, values } = line
                && *fact == change.fact
                && values.last() == Some(&from)
            {
                values.push(to);
                return;
            }
        }
        self.lines.push(Entry::Values {
            fact: &change.fact,
            values: vec![from, to],
        });
    }

    fn block(&self) -> String {
        let mut block = format!("\n{}", self.latest.selector);
        if let Some(name) = &self.latest.name {
            block.push_str(&format!(" \"{name}\""));
        }
        let lines: Vec<String> = (self.lines.iter())
            .map(|line| shoal_text::cut_bytes(line.text(), MAX_LINE_BYTES))
            .collect();
        match lines.as_slice() {
            [line] => block.push_str(&format!(": {line}")),
            lines => {
                block.push(':');
                let skipped = lines.len().saturating_sub(MAX_LINES);
                if skipped > 0 {
                    block.push_str(&format!("\n  {skipped} earlier changes"));
                }
                for line in &lines[skipped..] {
                    block.push_str(&format!("\n  {line}"));
                }
            }
        }
        block
    }
}

impl Entry<'_> {
    fn text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Values { fact, values } => {
                let word = |value: &Option<&str>| value.unwrap_or("none").to_owned();
                let words: Vec<String> = values.iter().map(word).collect();
                match words.as_slice() {
                    [_, now] if values[0].is_none() => format!("{fact}: {now}"),
                    words if words.len() > MAX_VALUES => format!(
                        "{fact}: {} → … → {} ({} changes)",
                        words[0],
                        words[words.len() - 1],
                        words.len() - 1
                    ),
                    words => format!("{fact}: {}", words.join(" → ")),
                }
            }
        }
    }
}

fn names_one(path: &Path) -> bool {
    matches!(path.entities, Entities::Query(Query::One(_)))
}

#[cfg(test)]
mod tests;
