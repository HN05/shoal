//! What a read of a watch's paths changes, decided from what the watch last
//! saw of each member.
use shoal_forge::updates::{Snapshot, WatchRecord};
use shoal_forge_types::items::reference::ItemRef;
use shoal_forge_types::updates::UpdateKind;
use shoal_protocol::following;
use shoal_protocol::time::UnixTime;
use shoal_protocol::watches::{WatchedChange, WatchedChanges};
use shoal_selectors::Selector;

use crate::facts::{FactChange, Facts, logged};
use crate::identity::Identity;
use crate::records::{Heard, Member, Position, What};

/// A read of what a watch's paths reach.
#[derive(Clone, Default)]
pub struct Reading {
    pub found: Vec<Found>,
    /// Those of the members last seen that the paths no longer list.
    pub missing: Vec<Missing>,
    /// The sources that listed only part of their members.
    pub partial: Vec<String>,
}

#[derive(Clone)]
pub struct Found {
    pub identity: Identity,
    pub selector: Selector,
    pub name: Option<String>,
    /// None where they could not be read.
    pub facts: Option<Facts>,
    pub activity: Activity,
}

#[derive(Clone)]
pub struct Missing {
    pub identity: Identity,
    pub access: Access,
    pub activity: Activity,
}

/// Whether the watch's space may read an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Reads,
    Refused,
    /// What decides it could not be read.
    Unknown,
}

/// What an entity's own history tells beside its facts.
#[derive(Clone)]
pub enum Activity {
    /// Shoal keeps no history of it.
    None,
    /// A history that could not be read.
    Unread,
    Events(Events),
    Item(Box<Snapshot>),
}

/// The events of a history since the watch's position in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Events {
    /// The history the numbers count in: another machine numbers its own.
    pub source: String,
    /// The number of the newest event read, whether or not it means
    /// anything to a watch.
    pub last: i64,
    /// The oldest first; none where the watch has no position in this
    /// history.
    pub texts: Vec<String>,
    pub kept: Kept,
    /// Whether the history was read after the facts, so that a position
    /// that starts here may lie past a change they lack.
    pub late: bool,
}

/// Whether a history still has everything since a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    Whole,
    /// It deleted older events than those read, maybe after the position.
    Unsure,
    /// It had more than a read takes.
    Cut,
}

impl Kept {
    /// What the newest entries of a history still have since `last`, the
    /// first of which is `oldest`. `full` says that older ones were left
    /// out.
    pub fn since(last: i64, oldest: Option<i64>, full: bool) -> Self {
        match oldest {
            Some(oldest) if oldest <= last => Self::Whole,
            Some(_) if full => Self::Cut,
            // The history was empty then.
            _ if last == 0 => Self::Whole,
            _ => Self::Unsure,
        }
    }
}

/// What the watch saw now, and the changes since.
#[derive(Clone, Default)]
pub struct Observed {
    pub members: Vec<Member>,
    pub changes: Vec<Heard>,
}

/// How a read follows the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follows {
    /// The one before it, while Shoal kept reading.
    Closely,
    /// One before the space was done, during which nothing was read.
    Suspension,
}

/// Compare `reading` with the members `held` when the watch last read;
/// without them, it is the watch's first read, which changes nothing.
pub fn observe(
    on: &WatchedChanges,
    held: Option<Vec<Member>>,
    reading: Reading,
    follows: Follows,
    at: UnixTime,
) -> Observed {
    let Some(held) = held else {
        let members = (reading.found.into_iter())
            .map(|found| Member::first_seen(found, &reading.partial, at))
            .collect();
        return Observed {
            members,
            changes: Vec::new(),
        };
    };
    let mut observed = Observed::default();
    let partial = reading.partial;
    let left = {
        let members = (held.iter()).map(|held| (&held.identity, held.partial.as_slice()));
        let listed =
            |identity: &Identity| (reading.found.iter()).any(|found| found.identity == *identity);
        let left = following::left(members, listed, &partial);
        left.into_iter().cloned().collect::<Vec<_>>()
    };
    let mut missing = reading.missing;
    let mut held = held;
    for found in reading.found {
        let before = (held.iter())
            .position(|held| held.identity == found.identity)
            .map(|index| held.remove(index));
        match before {
            Some(before) => {
                let seen = before.see(found, &partial, follows, at);
                observed.take(on, WatchedChange::Changed, seen.changes);
                observed.members.push(seen.member);
            }
            None => {
                let member = Member::first_seen(found, &partial, at);
                let state = member.state();
                observed.take(
                    on,
                    WatchedChange::Added,
                    vec![member.heard(What::Added { state }, at)],
                );
                observed.members.push(member);
            }
        }
    }
    for before in held {
        let gone = (missing.iter())
            .position(|gone| gone.identity == before.identity)
            .map(|index| missing.remove(index));
        let access = gone.as_ref().map_or(Access::Unknown, |gone| gone.access);
        match access {
            // Only a source that answers can say that it is gone.
            Access::Unknown => observed.members.push(before.unread(follows)),
            Access::Reads if !left.contains(&before.identity) => {
                observed.members.push(before.unread(follows));
            }
            Access::Refused => {
                let change = before.heard(What::AccessLost, at);
                observed.take(on, WatchedChange::Removed, vec![change]);
            }
            Access::Reads => {
                let activity = gone.map_or(Activity::None, |gone| gone.activity);
                let (last, removed) = before.leave(activity, at);
                observed.take(on, WatchedChange::Changed, last);
                observed.take(on, WatchedChange::Removed, vec![removed]);
            }
        }
    }
    observed
}

impl Observed {
    fn take(&mut self, on: &WatchedChanges, kind: WatchedChange, changes: Vec<Heard>) {
        if on.tells(kind) {
            self.changes.extend(changes);
        }
    }
}

struct Seen {
    member: Member,
    changes: Vec<Heard>,
}

/// What the history of a member told since a position in it.
struct Told {
    position: Option<Position>,
    events: Vec<String>,
    history: History,
    /// Whether the position starts anew, past a change the facts may lack.
    late: bool,
}

/// Whether a history told of everything since a position in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum History {
    /// Of nothing yet: the watch has a position in it only from now on.
    Started,
    Whole,
    /// Of nothing that came and went while nothing read it.
    Current,
    Cut,
}

impl Member {
    fn first_seen(found: Found, partial: &[String], at: UnixTime) -> Self {
        let told = Position::advance(None, found.activity, &found.identity, at);
        Self {
            position: told.position,
            late: told.late,
            identity: found.identity,
            selector: found.selector,
            name: found.name,
            facts: found.facts,
            partial: partial.to_vec(),
            behind: false,
        }
    }

    /// What is known of it now, in words.
    fn state(&self) -> String {
        (self.facts.as_ref())
            .map(Facts::summary)
            .unwrap_or_default()
    }

    fn heard(&self, what: What, at: UnixTime) -> Heard {
        Heard {
            identity: self.identity.clone(),
            selector: self.selector,
            name: self.name.clone(),
            what,
            at,
        }
    }

    /// What `found` changes of it, and it as `found` shows it.
    fn see(mut self, found: Found, partial: &[String], follows: Follows, at: UnixTime) -> Seen {
        self.selector = found.selector;
        self.name = found.name.or(self.name.take());
        self.partial = partial.to_vec();
        self.fall_behind(follows);
        let keeps_history = !matches!(found.activity, Activity::None);
        let whole = found.facts.is_some() && !matches!(found.activity, Activity::Unread);
        let catches_up = whole && self.behind;
        self.behind &= !whole;
        let told = Position::advance(self.position.take(), found.activity, &self.identity, at);
        let gap = match told.history {
            History::Whole => false,
            History::Started | History::Current => catches_up,
            History::Cut => true,
        };
        // The history lacks what changed before its position started.
        let tells = keeps_history && told.history != History::Started && !self.late;
        self.late = told.late || (self.late && !whole);
        let mut changes: Vec<What> = (told.events.into_iter())
            .map(|text| What::Event { text })
            .collect();
        let told_twice = |change: &FactChange| match &self.identity {
            Identity::Space { .. } => tells && !gap && logged(change),
            // Its activity tells of all of its facts but its merge queue.
            Identity::Item { .. } => tells && change.fact != "merge queue",
            _ => false,
        };
        let differs = match (&self.facts, &found.facts) {
            (Some(before), Some(now)) => before.changes(now),
            _ => Vec::new(),
        };
        changes.extend(
            (differs.into_iter())
                .filter(|change| !told_twice(change))
                .map(What::Fact),
        );
        self.facts = found.facts.or(self.facts);
        if gap {
            changes.push(What::Gap { now: self.state() });
        }
        self.position = told.position;
        let changes = (changes.into_iter())
            .map(|what| self.heard(what, at))
            .collect();
        Seen {
            member: self,
            changes,
        }
    }

    /// Nothing read it, and it did not leave.
    fn unread(mut self, follows: Follows) -> Self {
        self.fall_behind(follows);
        self
    }

    fn fall_behind(&mut self, follows: Follows) {
        self.behind |= follows == Follows::Suspension;
    }

    /// What it did last, and that it left.
    fn leave(mut self, activity: Activity, at: UnixTime) -> (Vec<Heard>, Heard) {
        let told = Position::advance(self.position.take(), activity, &self.identity, at);
        let last = (told.events.into_iter())
            .map(|text| self.heard(What::Event { text }, at))
            .collect();
        (last, self.heard(What::Removed, at))
    }
}

impl Position {
    /// What `activity` tells since `before`; nothing without it, since a
    /// watch starts silently.
    fn advance(
        before: Option<Self>,
        activity: Activity,
        identity: &Identity,
        at: UnixTime,
    ) -> Told {
        match (activity, identity) {
            (Activity::None, _) => Told {
                position: None,
                events: Vec::new(),
                history: History::Current,
                late: false,
            },
            (Activity::Events(events), _) => events.since(before),
            (Activity::Item(snapshot), Identity::Item { url }) => {
                Self::read_item(before, *snapshot, url, at)
            }
            (Activity::Unread | Activity::Item(_), _) => Told {
                history: match before {
                    Some(_) => History::Whole,
                    None => History::Started,
                },
                position: before,
                events: Vec::new(),
                late: false,
            },
        }
    }

    fn read_item(before: Option<Self>, now: Snapshot, url: &ItemRef, at: UnixTime) -> Told {
        let (record, updates, history) = match before {
            Some(Self::Item { state, record }) => {
                let mut record = record.with_state(state);
                let updates = record.observe(now, url.url(), at);
                // A forge gives an item as it is now, without a result that
                // a later one replaced.
                (record, updates, History::Current)
            }
            _ => {
                let mut record = WatchRecord::default();
                record.start_from(now, url.url(), at);
                (record, Vec::new(), History::Started)
            }
        };
        Told {
            position: Some(Self::Item {
                state: record.snapshot.state(),
                record: Box::new(record.kept()),
            }),
            events: (updates.into_iter())
                // The watch itself says what it could not read.
                .filter(|update| update.kind != UpdateKind::LookupFailed)
                .map(|update| update.message)
                .collect(),
            // Its activity is read once a path found it.
            late: history == History::Started,
            history,
        }
    }
}

impl Events {
    fn since(self, before: Option<Position>) -> Told {
        let position = Some(Position::Event {
            source: self.source.clone(),
            last: self.last,
        });
        let late = self.late;
        let (events, history, late) = match before {
            Some(Position::Event { source, .. }) if source == self.source => {
                let history = match self.kept {
                    Kept::Whole => History::Whole,
                    Kept::Unsure => History::Current,
                    Kept::Cut => History::Cut,
                };
                (self.texts, history, false)
            }
            Some(Position::Event { .. }) => (Vec::new(), History::Cut, late),
            _ => (Vec::new(), History::Started, late),
        };
        Told {
            position,
            events,
            history,
            late,
        }
    }
}

#[cfg(test)]
mod tests;
