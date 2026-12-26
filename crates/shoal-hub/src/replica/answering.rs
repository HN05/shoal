use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::{Context as _, Result};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    change_log::Sequence,
    hub::{Member, PublicKey},
    subscriptions::{
        catch_up::{CatchUp, Delivery, Reach, RecordNews},
        changes::Change,
        cursors::{Cursor, LogId},
    },
};
use shoal_replica::catch_up::{self, Answer, Served};
use shoal_store::State;

use super::rows::{self, StoredRow};
use crate::{kept_messages, log, members};

/// What the hub sent one follower: the listing, and for each listed
/// machine whose catch-up it answered, the number through which it sent
/// the machine's rows.
#[derive(Debug, Default)]
pub(crate) struct Follow {
    listed: Option<BTreeMap<MemberId, Reach>>,
    sent: BTreeMap<MemberId, Sequence>,
    /// The listed machines it told the follower it cannot read.
    unread: BTreeSet<MemberId>,
    /// The number through which the hub looked for rows to forward, from
    /// its first answer on.
    scanned: Option<Sequence>,
}

impl Follow {
    /// Take `listing` as the follower's, and return it when it differs
    /// from the one the follower holds.
    pub(crate) fn listed(
        &mut self,
        listing: BTreeMap<MemberId, Reach>,
    ) -> Option<BTreeMap<MemberId, Reach>> {
        if self.listed.as_ref() == Some(&listing) {
            return None;
        }
        self.sent.retain(|machine, _| listing.contains_key(machine));
        self.unread.retain(|machine| listing.contains_key(machine));
        self.listed = Some(listing.clone());
        Some(listing)
    }

    /// What answers `catch_up`, unless it asks of a machine the follower's
    /// listing leaves out.
    pub(crate) fn answer(
        &mut self,
        state: &State,
        catch_up: &CatchUp,
    ) -> Result<Option<RecordNews>> {
        let machine = catch_up.machine().filter(|machine| {
            (self.listed.as_ref()).is_some_and(|listed| listed.contains_key(*machine))
        });
        let Some(machine) = machine else {
            return Ok(None);
        };
        let log = hub_log(state)?;
        self.scanned.get_or_insert(log.1);
        if !readable(state, machine) {
            self.unread.insert(machine.clone());
            return Ok(Some(RecordNews::Unreadable(machine.clone())));
        }
        let after = |after: Sequence| -> Vec<&StoredRow> {
            (rows::of(state, machine))
                .filter(|row| row.sequence > after)
                .collect()
        };
        let delivery = answered(machine, answer(state, &log, machine, catch_up, after));
        self.sent.insert(machine.clone(), log.1);
        Ok(Some(RecordNews::Delivery(delivery)))
    }

    /// The deliveries of each answered machine whose rows changed since
    /// the hub last sent it: the changes after that, or a snapshot once the
    /// hub forgot one of their removals. A machine the follower heard is
    /// unreadable gets a snapshot once its rows are readable. It reads only
    /// the rows numbered since the last forward, and those snapshots.
    pub(crate) fn forward(&mut self, state: &State) -> Result<Vec<Delivery>> {
        let log = hub_log(state)?;
        let Some(scanned) = self.scanned.replace(log.1) else {
            return Ok(Vec::new());
        };
        let mut changed: BTreeMap<&MemberId, Vec<&StoredRow>> = BTreeMap::new();
        for row in rows::numbered(state, scanned, log.1) {
            if (self.sent.get(&row.machine)).is_some_and(|sent| row.sequence > *sent) {
                changed.entry(&row.machine).or_default().push(row);
            }
        }
        let mut deliveries = self.read_again(state, &log);
        for (machine, sent) in &mut self.sent {
            let held = Cursor {
                machine: Some(machine.clone()),
                log: log.0.clone(),
                sequence: *sent,
            };
            let rows = changed.remove(machine).unwrap_or_default();
            let after = |after: Sequence| -> Vec<&StoredRow> {
                rows.into_iter()
                    .filter(|row| row.sequence > after)
                    .collect()
            };
            let catch_up = CatchUp::After(held);
            let delivery = answered(machine, answer(state, &log, machine, &catch_up, after));
            if let Delivery::Batch { changes, .. } = &delivery
                && changes.is_empty()
            {
                continue;
            }
            *sent = log.1;
            deliveries.push(delivery);
        }
        Ok(deliveries)
    }

    /// The snapshot of each machine whose rows became readable since the
    /// follower heard that they are not.
    fn read_again(&mut self, state: &State, log: &(LogId, Sequence)) -> Vec<Delivery> {
        let again = (self.unread).extract_if(.., |machine| readable(state, machine));
        (again.collect::<Vec<_>>().into_iter())
            .map(|machine| {
                let catch_up = CatchUp::Snapshot(Some(machine.clone()));
                let answer = answer(state, log, &machine, &catch_up, |_| Vec::new());
                let delivery = answered(&machine, answer);
                self.sent.insert(machine, log.1);
                delivery
            })
            .collect()
    }
}

/// Whether this release wrote what the hub keeps of `machine`.
fn readable(state: &State, machine: &MemberId) -> bool {
    rows::source(state, machine).is_none_or(|source| source.readable())
}

/// The machines the hub serves `follower`, but `follower` itself, and
/// whether the rows follow each: online while the hub takes its push, else
/// away since the rows last held its view, or since it joined.
pub(crate) fn listing(
    state: &State,
    own: &PublicKey,
    pushing: &HashSet<MemberId>,
    follower: &MemberId,
) -> BTreeMap<MemberId, Reach> {
    let reach = |member: &Member| {
        if pushing.contains(&member.id) {
            return Reach::Online;
        }
        let current = rows::source(state, &member.id).and_then(|source| source.current_at);
        Reach::Away {
            since: current.unwrap_or(member.joined_at),
        }
    };
    (members::list(state, own).into_iter())
        .filter(|member| &member.id != follower)
        .map(|member| (member.id.clone(), reach(&member)))
        .collect()
}

fn hub_log(state: &State) -> Result<(LogId, Sequence)> {
    rows::log(state).context("the hub's replica has no log of this release")
}

/// `answer`'s delivery, once the log says how many of `machine`'s rows it
/// left out.
fn answered(machine: &MemberId, (delivery, skipped): (Delivery, usize)) -> Delivery {
    if skipped > 0 {
        log!("hub: left out {skipped} rows of {machine} that another release wrote");
    }
    delivery
}

/// What answers `catch_up` of `machine` from its rows, through the last
/// number of `log`, and how many rows it leaves out because another
/// release wrote them. `after` gives the machine's rows numbered after a
/// number.
fn answer<'a>(
    state: &'a State,
    log: &(LogId, Sequence),
    machine: &MemberId,
    catch_up: &CatchUp,
    after: impl FnOnce(Sequence) -> Vec<&'a StoredRow>,
) -> (Delivery, usize) {
    let cursor = Cursor {
        machine: Some(machine.clone()),
        log: log.0.clone(),
        sequence: log.1,
    };
    let source = rows::source(state, machine);
    let served = Served {
        log: log.0.clone(),
        expired_through: source.map_or(Sequence::START, |source| source.expired_through),
    };
    let mut skipped = 0;
    let mut change = |row: &StoredRow| {
        let change = kept_messages::take(&row.change).ok();
        skipped += usize::from(change.is_none());
        change
    };
    let delivery = match catch_up::answer(catch_up, &served) {
        Answer::Snapshot => Delivery::Snapshot {
            cursor,
            members: (rows::of(state, machine).filter_map(&mut change))
                .filter_map(|change| match change {
                    Change::Put(member) => Some(*member),
                    Change::Remove(_) => None,
                })
                .collect(),
        },
        Answer::After(from) => Delivery::Batch {
            after: from,
            cursor,
            changes: (after(from).into_iter()).filter_map(&mut change).collect(),
        },
    };
    (delivery, skipped)
}

#[cfg(test)]
mod tests;
