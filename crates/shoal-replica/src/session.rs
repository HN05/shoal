use std::collections::{BTreeMap, btree_map::Entry};

use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    change_log::Sequence,
    subscriptions::{
        catch_up::{CatchUp, Delivery, Reach},
        changes::Changes,
        cursors::Cursor,
        records::RecordKind,
        replica::{Every, Replica},
    },
};
use shoal_time::UnixTime;

use crate::kinds::is_state;

mod deliveries;

pub use deliveries::{Judgement, judge};

/// One replica's catch-up with the peer that serves it other machines'
/// records, over a link that opens and closes. It applies what the peer
/// delivers to the replica it is given.
#[derive(Debug, Clone, Default)]
pub struct Session {
    open: bool,
    sources: BTreeMap<Option<MemberId>, Source>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    Current,
    Stale { last_current: UnixTime },
}

/// How far a replica holds one machine's records, which its store keeps
/// beside them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub machine: Option<MemberId>,
    /// None once the store lost the records but not since when they are
    /// stale, as after an update to a release that cannot read them.
    pub cursor: Option<Cursor>,
    pub last_current: UnixTime,
}

/// What a step changed in the replica, as one batch per machine it applied
/// or dropped, even one whose copies stayed as they were, and what to ask
/// the peer for.
#[derive(Debug, Default)]
#[must_use]
pub struct Outcome {
    pub changes: Vec<Changes>,
    pub catch_up: Vec<CatchUp>,
}

#[derive(Debug, Clone)]
pub(crate) struct Source {
    pub(crate) reach: Reach,
    /// How far the replica holds the machine's state kinds, which one
    /// stream numbers.
    pub(crate) state: Option<Cursor>,
    /// Whether a delivery applied since the link opened.
    pub(crate) caught_up: bool,
    /// Whether a catch-up waits for its answer.
    pub(crate) awaiting: bool,
    /// Whether the peer answered the last catch-up that it cannot read the
    /// machine's records.
    unreadable: bool,
    /// None until the first delivery applies.
    freshness: Option<Freshness>,
}

impl Session {
    /// The session of a replica that starts from its stored records, held
    /// as `held` says, before any link opens.
    pub fn restored(held: impl IntoIterator<Item = Held>) -> Self {
        let sources = (held.into_iter())
            .map(|held| (held.machine.clone(), Source::restored(held)))
            .collect();
        Self {
            open: false,
            sources,
        }
    }

    /// How far the replica holds each machine it ever caught up with, as
    /// its store keeps it at `now`.
    pub fn held(&self, now: UnixTime) -> impl Iterator<Item = Held> {
        (self.sources.iter()).filter_map(move |(machine, source)| source.held(machine, now))
    }

    /// Ask the peer for every listed machine's changes after its cursor, or
    /// for a snapshot of a machine without one.
    pub fn opened(&mut self) -> Vec<CatchUp> {
        self.open = true;
        (self.sources.iter_mut())
            .filter_map(|(machine, source)| source.ask(source.catch_up(machine)))
            .collect()
    }

    pub fn lost(&mut self, at: UnixTime) {
        self.open = false;
        for source in self.sources.values_mut() {
            source.lose(at);
        }
    }

    /// Take the peer's listing of the source machines: drop the records and
    /// cursors of each machine it no longer lists, and ask for a snapshot of
    /// each machine it newly lists.
    pub fn listed(
        &mut self,
        listing: BTreeMap<Option<MemberId>, Reach>,
        replica: &mut Replica,
    ) -> Outcome {
        let changes = self.drop_unlisted(&listing, replica);
        let catch_up = (listing.into_iter())
            .filter_map(|(machine, reach)| self.list(machine, reach))
            .collect();
        Outcome { changes, catch_up }
    }

    /// Apply what the peer delivered of a listed machine while the link is
    /// open, or ask again where it does not continue the held cursor.
    pub fn delivered(&mut self, delivery: Delivery, replica: &mut Replica) -> Outcome {
        let machine = &delivery.cursor().machine;
        let source = self.sources.get_mut(machine).filter(|_| self.open);
        let Some(source) = source else {
            return Outcome::default();
        };
        match judge(source.state.as_ref(), &delivery) {
            Judgement::Apply => Outcome {
                changes: vec![source.apply(delivery, replica)],
                catch_up: Vec::new(),
            },
            Judgement::Stale => Outcome::default(),
            Judgement::Resync(asked) => Outcome {
                changes: Vec::new(),
                catch_up: source.ask(asked).into_iter().collect(),
            },
        }
    }

    /// Take the peer's answer that it cannot read `machine`'s records. The
    /// machine stays as it is, neither empty nor caught up with, until the
    /// peer sends its snapshot.
    pub fn unreadable(&mut self, machine: Option<&MemberId>) {
        let source = self.sources.get_mut(&machine.cloned());
        if let Some(source) = source.filter(|_| self.open) {
            source.awaiting = false;
            source.unreadable = true;
        }
    }

    /// Whether the replica holds every listed machine's records, but those
    /// the peer cannot read.
    pub fn complete(&self) -> bool {
        (self.sources.values()).all(|source| source.state.is_some() || source.unreadable)
    }

    pub fn lists(&self, machine: Option<&MemberId>) -> bool {
        self.sources.contains_key(&machine.cloned())
    }

    pub fn cursor(&self, machine: Option<&MemberId>, kind: RecordKind) -> Option<&Cursor> {
        let source = self.sources.get(&machine.cloned())?;
        source.state.as_ref().filter(|_| is_state(kind))
    }

    /// Every listed machine, with no freshness until its first delivery
    /// applies.
    pub fn machines(&self) -> impl Iterator<Item = (Option<&MemberId>, Option<Freshness>)> {
        (self.sources.iter()).map(|(machine, source)| (machine.as_ref(), source.freshness))
    }

    pub fn freshness(&self, machine: Option<&MemberId>) -> Option<Freshness> {
        self.sources.get(&machine.cloned())?.freshness
    }

    #[cfg(test)]
    pub(crate) fn source(&self, machine: Option<&MemberId>) -> Option<&Source> {
        self.sources.get(&machine.cloned())
    }

    /// Ask for a snapshot of a machine listed anew while the link is open.
    fn list(&mut self, machine: Option<MemberId>, reach: Reach) -> Option<CatchUp> {
        match self.sources.entry(machine) {
            Entry::Occupied(mut entry) => {
                entry.get_mut().reach_changed(reach);
                None
            }
            Entry::Vacant(entry) => {
                let asked = CatchUp::Snapshot(entry.key().clone());
                let source = entry.insert(Source::new(reach));
                self.open.then(|| source.ask(asked)).flatten()
            }
        }
    }

    fn drop_unlisted(
        &mut self,
        listing: &BTreeMap<Option<MemberId>, Reach>,
        replica: &mut Replica,
    ) -> Vec<Changes> {
        let unlisted: Vec<Option<MemberId>> = (self.sources.keys())
            .filter(|machine| !listing.contains_key(*machine))
            .cloned()
            .collect();
        (unlisted.into_iter())
            .map(|machine| {
                self.sources.remove(&machine);
                let changes = replica.replace(machine.as_ref(), Sequence::START, [], &Every);
                Changes {
                    machine,
                    sequence: Sequence::START,
                    changes,
                }
            })
            .collect()
    }
}

impl Source {
    fn new(reach: Reach) -> Self {
        Self {
            reach,
            state: None,
            caught_up: false,
            awaiting: false,
            unreadable: false,
            freshness: None,
        }
    }

    /// The peer lists its machines before it answers, so the reach stands
    /// only until then.
    fn restored(held: Held) -> Self {
        let last_current = held.last_current;
        Self {
            state: held.cursor,
            freshness: Some(Freshness::Stale { last_current }),
            ..Self::new(Reach::Away {
                since: last_current,
            })
        }
    }

    fn held(&self, machine: &Option<MemberId>, now: UnixTime) -> Option<Held> {
        let last_current = match self.freshness? {
            Freshness::Current => now,
            Freshness::Stale { last_current } => last_current,
        };
        Some(Held {
            machine: machine.clone(),
            cursor: self.state.clone(),
            last_current,
        })
    }

    fn catch_up(&self, machine: &Option<MemberId>) -> CatchUp {
        match &self.state {
            Some(cursor) => CatchUp::After(cursor.clone()),
            None => CatchUp::Snapshot(machine.clone()),
        }
    }

    /// Ask once until an answer applies or the link closes.
    fn ask(&mut self, catch_up: CatchUp) -> Option<CatchUp> {
        (!std::mem::replace(&mut self.awaiting, true)).then_some(catch_up)
    }

    fn apply(&mut self, delivery: Delivery, replica: &mut Replica) -> Changes {
        let (cursor, changes) = match delivery {
            Delivery::Snapshot { cursor, members } => {
                let machine = cursor.machine.as_ref();
                let changes = replica.replace(machine, cursor.sequence, members, &Every);
                (cursor, changes)
            }
            Delivery::Batch {
                cursor, changes, ..
            } => {
                let batch = Changes {
                    machine: cursor.machine.clone(),
                    sequence: cursor.sequence,
                    changes,
                };
                (cursor, replica.apply(&batch, &Every))
            }
        };
        let applied = Changes {
            machine: cursor.machine.clone(),
            sequence: cursor.sequence,
            changes,
        };
        self.state = Some(cursor);
        self.caught_up = true;
        self.awaiting = false;
        self.unreadable = false;
        self.settle();
        applied
    }

    fn reach_changed(&mut self, reach: Reach) {
        self.reach = reach;
        self.settle();
    }

    fn lose(&mut self, at: UnixTime) {
        self.caught_up = false;
        self.awaiting = false;
        if self.freshness == Some(Freshness::Current) {
            self.freshness = Some(Freshness::Stale { last_current: at });
        }
    }

    /// A machine caught up with is as current as the peer's copy of it.
    fn settle(&mut self) {
        if !self.caught_up {
            return;
        }
        self.freshness = Some(match self.reach {
            Reach::Online => Freshness::Current,
            Reach::Away { since } => Freshness::Stale {
                last_current: since,
            },
        });
    }
}

#[cfg(test)]
mod tests;
