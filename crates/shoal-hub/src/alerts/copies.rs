//! The hub's copy of every machine's alerts to the user. What another
//! machine did to an alert stays on the copy until the alert's own machine
//! reports doing the same, so a report sent meanwhile undoes nothing.
use anyhow::{Result, anyhow};
use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    alerts::{Alert, MarkedAlert},
    hub::{
        Machine,
        alerts::{AlertCopies, AlertMarks, UsersAlerts},
    },
};
use tokio::sync::broadcast;

use crate::{
    kept_messages::{self, Kept},
    log, members,
};
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    /// The hub's copy of a machine's alert to the user, kept as the machine
    /// sent it, with what other machines did to it.
    pub(crate) AlertCopyKind(StoredCopy) kind hub_user_alerts {
        const INDEXES: &'static [Index<StoredCopy>] = &[BY_MEMBER];

        fn key(copy: &StoredCopy) -> Key {
            copy_key(&copy.member_id, copy.id)
        }
    }
    schema = crate::SCHEMA;
    writer = AlertCopyWriter;
    samples = tests::copies();
}

/// The copies of each machine's alerts.
const BY_MEMBER: Index<StoredCopy> = Index {
    name: "by_member",
    key: |copy| Some(Key::new(copy.member_id.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCopy {
    member_id: MemberId,
    id: i64,
    /// The revision of the alert that the copy holds.
    seq: i64,
    alert: Kept,
    /// Whether another machine read it, which the alert's machine has not
    /// reported doing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    read_marked: bool,
    /// Whether another machine cleared it, as the read mark.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    deleted: bool,
}

/// The key of the hub's copy of `member`'s alert `id`.
fn copy_key(member: &MemberId, id: i64) -> Key {
    Key::of(&[member.as_str(), &id.to_string()])
}

/// The hub's copy of `member`'s alert `id`.
fn copy_of<'s>(state: &'s State, member: &MemberId, id: i64) -> Option<&'s StoredCopy> {
    state.get::<AlertCopyKind>(&copy_key(member, id))
}

/// How many changes a follower may fall behind before it reads every copy
/// again.
const BACKLOG: usize = 256;

/// The changes to the hub's copies, as they come.
pub(crate) struct Changes(broadcast::Sender<AlertCopies>);

impl Default for Changes {
    fn default() -> Self {
        Self(broadcast::channel(BACKLOG).0)
    }
}

impl Changes {
    pub(crate) fn send(&self, change: AlertCopies) {
        // None follows while no member does.
        let _ = self.0.send(change);
    }

    /// Hear of the changes from now on.
    pub(crate) fn follow(&self) -> broadcast::Receiver<AlertCopies> {
        self.0.subscribe()
    }
}

/// Keep `member`'s report of its alerts to the user as the hub's copies,
/// returning what changed of them, none when nothing did. A copy another
/// machine read stays read, and one it cleared stays out, until `member`
/// reports doing the same.
pub(crate) fn record(
    tx: &Write<'_>,
    member: &MemberId,
    users: UsersAlerts,
) -> Result<Option<AlertCopies>> {
    let name = members::name(&tx.state(), member)
        .ok_or_else(|| anyhow!("the hub has no member {member}"))?;
    let machine = Machine {
        id: member.clone(),
        name,
    };
    let kept = match &users {
        UsersAlerts::Whole(_) => kept_numbers(&tx.state(), member),
        UsersAlerts::Changes { .. } => Vec::new(),
    };
    let (alerts, gone) = reconciled(users, kept);
    let mut removed = Vec::new();
    for id in gone {
        let shown = !cleared(&tx.state(), member, id);
        if tx.remove(&AlertCopyWriter::new(), &copy_key(member, id)) && shown {
            removed.push(id);
        }
    }
    let mut changed = Vec::new();
    for mut alert in alerts {
        alert.machine = Some(machine.clone());
        let marks = marks_of(&tx.state(), member, MarkedAlert::of(&alert)).unwrap_or_default();
        if marks.deleted {
            continue;
        }
        let read_marked = marks.read && !alert.read;
        alert.read |= marks.read;
        if write_copy(tx, member, &alert, read_marked)? {
            changed.push(alert);
        }
    }
    Ok(changes(member, changed, removed))
}

/// The alerts a report `users` brings and the numbers of those gone from
/// it: those it removed, or for a whole report, those of `kept` it lacks.
fn reconciled(users: UsersAlerts, kept: Vec<i64>) -> (Vec<Alert>, Vec<i64>) {
    match users {
        UsersAlerts::Whole(alerts) => {
            let reported: HashSet<i64> = alerts.iter().map(|alert| alert.id).collect();
            let gone = (kept.into_iter())
                .filter(|id| !reported.contains(id))
                .collect();
            (alerts, gone)
        }
        UsersAlerts::Changes { changed, removed } => (changed, removed),
    }
}

/// Keep `alert` as the hub's copy of `member`'s alert, read by another
/// machine when `read_marked`, returning whether the copy changed.
fn write_copy(tx: &Write<'_>, member: &MemberId, alert: &Alert, read_marked: bool) -> Result<bool> {
    let kept = kept_messages::keep(alert)?;
    let state = tx.state();
    let old = copy_of(&state, member, alert.id);
    if old.is_some_and(|old| old.alert == kept && old.read_marked == read_marked) {
        return Ok(false);
    }
    // A copy of a newer alert that took the number drops the marks of the
    // one before.
    let copy = StoredCopy {
        member_id: member.clone(),
        id: alert.id,
        seq: alert.seq,
        alert: kept,
        read_marked,
        deleted: false,
    };
    tx.put(&AlertCopyWriter::new(), copy);
    Ok(true)
}

/// Take what another machine did to `member`'s alerts to the user into
/// the hub's copies, returning what changed of them, none when nothing did.
pub(crate) fn mark(
    tx: &Write<'_>,
    member: &MemberId,
    marks: &AlertMarks,
) -> Result<Option<AlertCopies>> {
    let mut changed = Vec::new();
    for marked in &marks.read {
        let Some(mut alert) = shown(&tx.state(), member, *marked) else {
            continue;
        };
        if alert.read {
            continue;
        }
        alert.read = true;
        mark_read(tx, member, &alert)?;
        changed.push(alert);
    }
    let mut removed = Vec::new();
    for marked in &marks.deleted {
        if current(&tx.state(), member, *marked) && mark_deleted(tx, member, marked.id) {
            removed.push(marked.id);
        }
    }
    Ok(changes(member, changed, removed))
}

/// Record that another machine read the hub's copy of `member`'s `alert`.
fn mark_read(tx: &Write<'_>, member: &MemberId, alert: &Alert) -> Result<()> {
    let state = tx.state();
    let Some(copy) = copy_of(&state, member, alert.id) else {
        return Ok(());
    };
    let copy = StoredCopy {
        alert: kept_messages::keep(alert)?,
        read_marked: true,
        ..copy.clone()
    };
    tx.put(&AlertCopyWriter::new(), copy);
    Ok(())
}

/// Record that another machine deleted the hub's copy of `member`'s alert
/// `id`, returning whether it was not deleted already.
fn mark_deleted(tx: &Write<'_>, member: &MemberId, id: i64) -> bool {
    let state = tx.state();
    let Some(copy) = copy_of(&state, member, id).filter(|copy| !copy.deleted) else {
        return false;
    };
    let copy = StoredCopy {
        deleted: true,
        ..copy.clone()
    };
    tx.put(&AlertCopyWriter::new(), copy);
    true
}

/// The hub's copies of `member`'s alerts, by number.
fn copies_of<'s>(state: &'s State, member: &MemberId) -> Vec<&'s StoredCopy> {
    let mut copies: Vec<_> =
        (state.find::<AlertCopyKind>(&BY_MEMBER, &Key::new(member.as_str()))).collect();
    copies.sort_by_key(|copy| copy.id);
    copies
}

/// What other machines did to `member`'s alerts to the user that it has
/// not reported doing yet.
pub(crate) fn pending(state: &State, member: &MemberId) -> AlertMarks {
    let mut marks = AlertMarks::default();
    for copy in copies_of(state, member) {
        let marked = MarkedAlert {
            id: copy.id,
            seq: copy.seq,
        };
        match (copy.deleted, copy.read_marked) {
            (true, _) => marks.deleted.push(marked),
            (false, true) => marks.read.push(marked),
            (false, false) => {}
        }
    }
    marks
}

/// Every machine's alerts to the user but `except`'s, without those
/// another machine cleared.
pub(crate) fn others(state: &State, except: &MemberId) -> Vec<Alert> {
    let mut copies: Vec<_> = (state.all::<AlertCopyKind>())
        .filter(|copy| &copy.member_id != except && !copy.deleted)
        .collect();
    copies.sort_by(|a, b| (&a.member_id, a.id).cmp(&(&b.member_id, b.id)));
    copies
        .into_iter()
        .filter_map(|copy| readable(&copy.alert))
        .collect()
}

/// Drop `member`'s alerts, as once the hub revoked it.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) {
    for id in kept_numbers(&tx.state(), member) {
        tx.remove(&AlertCopyWriter::new(), &copy_key(member, id));
    }
}

/// Whether `change` is about `member`'s own alerts, which it keeps itself.
pub(crate) fn about(change: &AlertCopies, member: &MemberId) -> bool {
    match change {
        AlertCopies::Changed { machine, .. } | AlertCopies::Dropped { machine } => {
            machine == member
        }
        AlertCopies::Whole(_) => false,
    }
}

/// The change to `member`'s copies that `changed` and `removed` make, none
/// when they are empty.
fn changes(member: &MemberId, changed: Vec<Alert>, mut removed: Vec<i64>) -> Option<AlertCopies> {
    removed.sort_unstable();
    (!changed.is_empty() || !removed.is_empty()).then(|| AlertCopies::Changed {
        machine: member.clone(),
        changed,
        removed,
    })
}

/// What another machine did to `member`'s alert `marked` that it has not
/// reported doing, none without a copy of it.
fn marks_of(state: &State, member: &MemberId, marked: MarkedAlert) -> Option<Marks> {
    let copy = copy_of(state, member, marked.id).filter(|copy| copy.seq == marked.seq)?;
    Some(Marks {
        read: copy.read_marked,
        deleted: copy.deleted,
    })
}

/// Whether the hub's copy of `member`'s alert holds the revision `marked`
/// names.
fn current(state: &State, member: &MemberId, marked: MarkedAlert) -> bool {
    copy_of(state, member, marked.id).is_some_and(|copy| copy.seq == marked.seq)
}

/// Whether another machine cleared the hub's copy of `member`'s alert
/// `id`.
fn cleared(state: &State, member: &MemberId, id: i64) -> bool {
    copy_of(state, member, id).is_some_and(|copy| copy.deleted)
}

/// The hub's copy of `member`'s alert `marked`, unless another machine
/// cleared it.
fn shown(state: &State, member: &MemberId, marked: MarkedAlert) -> Option<Alert> {
    let copy =
        copy_of(state, member, marked.id).filter(|copy| copy.seq == marked.seq && !copy.deleted)?;
    readable(&copy.alert)
}

/// The alert `kept` holds, none when this release no longer reads it,
/// which the machine's next copies replace.
fn readable(kept: &Kept) -> Option<Alert> {
    kept_messages::take(kept)
        .inspect_err(|error| log!("hub: left out a copy of an alert: {error:#}"))
        .ok()
}

/// What other machines did to an alert that its machine has not reported
/// doing.
#[derive(Default)]
struct Marks {
    read: bool,
    deleted: bool,
}

fn kept_numbers(state: &State, member: &MemberId) -> Vec<i64> {
    copies_of(state, member)
        .iter()
        .map(|copy| copy.id)
        .collect()
}

#[cfg(test)]
mod tests;
