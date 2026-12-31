//! What file sync decides, apart from files, records and links. The
//! [spec](../../../specs/worktree_sync.qnt) models each decision, and its
//! traces replay against them. A content is anything a file holds, a
//! deletion included.
use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use shoal_protocol::file_sync::Version;

/// What a copy last took from the home for one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Synced<C> {
    pub content: C,
    pub version: Version,
}

/// A replica's change of one file, which names the version it was based on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Change<C> {
    pub content: C,
    pub based_on: Version,
}

/// The change of a file that the home last applied from one replica, so a
/// replica that lost the answer can send it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Taken<C> {
    pub change: Change<C>,
    pub version: Version,
}

/// The version the home's own saves take, as one change set, or none when
/// it saved nothing since its last scan.
pub fn own_change_set(seq: Version, changed: &BTreeSet<String>) -> Option<Version> {
    (!changed.is_empty()).then_some(seq + 1)
}

/// What the home does with one change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ordered {
    /// The home has that content already.
    Same,
    /// The home applied this very change before, at that version.
    Taken(Version),
    Apply,
    /// A change since its version replaced the file, so it loses.
    SetAside,
}

pub fn ordered<C: PartialEq>(
    current: &Synced<C>,
    taken: Option<&Taken<C>>,
    change: &Change<C>,
) -> Ordered {
    if change.content == current.content {
        return Ordered::Same;
    }
    match taken {
        Some(taken) if taken.change == *change => Ordered::Taken(taken.version),
        _ if change.based_on >= current.version => Ordered::Apply,
        // The home's file is still this replica's own change, which it
        // saved over before the answer to it arrived.
        Some(taken)
            if taken.version == current.version && change.based_on >= taken.change.based_on =>
        {
            Ordered::Apply
        }
        _ => Ordered::SetAside,
    }
}

/// What the home tells a replica of one change it sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome<C> {
    Applied(Version),
    /// The change is kept aside, and the replica takes the home's file.
    SetAside(Synced<C>),
}

/// The home's answer to one round, before it writes anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received<C> {
    /// The home's sequence number once the round's change set applies.
    pub seq: Version,
    /// The files the change set writes, each at `seq`.
    pub applied: BTreeMap<String, C>,
    pub outcomes: BTreeMap<String, Outcome<C>>,
}

/// Orders a round's `changes` against the home's files as `current` gives
/// them, once the home took its own saves up to `seq`. The changes that
/// apply are one change set.
pub fn received<C: PartialEq + Clone>(
    seq: Version,
    current: impl Fn(&str) -> Synced<C>,
    taken: &BTreeMap<String, Taken<C>>,
    changes: &BTreeMap<String, Change<C>>,
) -> Received<C> {
    let ordered: Vec<(&String, &Change<C>, Synced<C>, Ordered)> = (changes.iter())
        .map(|(path, change)| {
            let now = current(path);
            let decision = ordered(&now, taken.get(path), change);
            (path, change, now, decision)
        })
        .collect();
    let applies = (ordered.iter()).any(|(.., decision)| *decision == Ordered::Apply);
    let seq = seq + Version::from(applies);
    let mut received = Received {
        seq,
        applied: BTreeMap::new(),
        outcomes: BTreeMap::new(),
    };
    for (path, change, now, decision) in ordered {
        let outcome = match decision {
            Ordered::Same => Outcome::Applied(now.version),
            Ordered::Taken(version) => Outcome::Applied(version),
            Ordered::Apply => {
                received
                    .applied
                    .insert(path.clone(), change.content.clone());
                Outcome::Applied(seq)
            }
            Ordered::SetAside => Outcome::SetAside(now),
        };
        received.outcomes.insert(path.clone(), outcome);
    }
    received
}

/// The home's answer once it wrote what it applied. A file it could not
/// write, since its disk no longer held what the home recorded, has a save
/// the home has yet to order, so the change loses as to an older version.
/// The change set stays empty when nothing was written. `seq` is the
/// home's sequence number before the round.
pub fn written<C: Clone>(
    mut received: Received<C>,
    seq: Version,
    unwritten: &BTreeSet<String>,
    current: impl Fn(&str) -> Synced<C>,
) -> Received<C> {
    for path in unwritten {
        if received.applied.remove(path).is_some() {
            received
                .outcomes
                .insert(path.clone(), Outcome::SetAside(current(path)));
        }
    }
    if received.applied.is_empty() {
        received.seq = seq;
    }
    received
}

/// The files whose current content a replica that has seen `seen` takes:
/// those written since, and those it held back.
pub fn updates<'a>(
    versions: impl IntoIterator<Item = (&'a String, &'a Version)>,
    seen: Version,
    held_back: &BTreeSet<String>,
) -> BTreeSet<String> {
    let since = (versions.into_iter())
        .filter(|(_, version)| **version > seen)
        .map(|(path, _)| path.clone());
    since.chain(held_back.iter().cloned()).collect()
}

/// What a replica does with a file the home's answer names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taking<C> {
    /// The home applied the content the replica sent. The replica records
    /// it whatever its disk holds now, so a later save there is a change
    /// based on it.
    Record(Synced<C>),
    /// The replica writes the home's file where its disk still holds a
    /// content [`replaceable`] names, and otherwise holds it back.
    Write(Synced<C>),
}

impl<C> Taking<C> {
    pub fn synced(&self) -> &Synced<C> {
        match self {
            Self::Record(synced) | Self::Write(synced) => synced,
        }
    }
}

/// What a replica takes for a file from the outcome of its change, if it
/// sent one, unless an update gives a later version, as for a change the
/// home applied before. `sent` is the content it sent.
pub fn taking<C: Clone>(
    sent: Option<&C>,
    outcome: Option<&Outcome<C>>,
    update: Option<&Synced<C>>,
) -> Option<Taking<C>> {
    let from_outcome = match (outcome, sent) {
        (Some(Outcome::SetAside(current)), _) => Some(Taking::Write(current.clone())),
        (Some(Outcome::Applied(version)), Some(sent)) => Some(Taking::Record(Synced {
            content: sent.clone(),
            version: *version,
        })),
        (Some(Outcome::Applied(_)), None) | (None, _) => None,
    };
    match (from_outcome, update) {
        (Some(taken), Some(update)) if update.version > taken.synced().version => {
            Some(Taking::Write(update.clone()))
        }
        (Some(taken), _) => Some(taken),
        (None, update) => update.cloned().map(Taking::Write),
    }
}

/// The contents a replica's file may hold for the home's file to replace
/// it: what the replica last took, what its round sent, which the home
/// has, and a save it set aside earlier, which it kept. Any other content
/// is a save the replica has yet to send.
pub fn replaceable<C: Clone>(last: &C, sent: Option<&C>, set_aside: Option<&C>) -> Vec<C> {
    (std::iter::once(last).chain(sent).chain(set_aside))
        .cloned()
        .collect()
}

/// A replica's saves split into those it set aside already, whose file
/// still holds the content kept when its path blocked the write that
/// followed, and the others. A save is kept and told once.
pub fn set_aside_before<C: PartialEq>(
    set_aside: &BTreeMap<String, C>,
    changed: BTreeMap<String, C>,
) -> (BTreeMap<String, C>, BTreeMap<String, C>) {
    (changed.into_iter()).partition(|(file, content)| set_aside.get(file) == Some(content))
}

/// The saves set aside whose file still holds them after a round's writes:
/// those of `set_aside` and `lost` but for the files it `wrote`.
pub fn still_set_aside<C: Clone>(
    mut set_aside: BTreeMap<String, C>,
    lost: &BTreeMap<String, C>,
    wrote: &BTreeSet<String>,
) -> BTreeMap<String, C> {
    set_aside.extend(
        lost.iter()
            .map(|(file, content)| (file.clone(), content.clone())),
    );
    set_aside.retain(|file, _| !wrote.contains(file));
    set_aside
}

/// What a replica's scan does with a file its party changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaving {
    Send,
    /// A read-only replica keeps the save aside and takes the home's file
    /// back.
    Refuse,
}

pub fn leaving(writable: bool) -> Leaving {
    match writable {
        true => Leaving::Send,
        false => Leaving::Refuse,
    }
}

/// The files a destination that has seen `target` still lacks a change of:
/// those it held back from a version before `target`.
pub fn not_applied(
    held_back: &BTreeSet<String>,
    version_of: impl Fn(&str) -> Version,
    target: Version,
) -> BTreeSet<String> {
    (held_back.iter())
        .filter(|path| version_of(path) < target)
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests;
