//! What a write's commit does with its record changes before SQLite
//! commits: it removes or refuses what refers to each removed record and
//! table row, checks every invariant the kinds declare, and appends the
//! changes to the log, as `docs/design/daemon.md` says under Invariants.
use std::sync::Arc;

use anyhow::{Result, bail};
use rusqlite::Connection;
use shoal_protocol::time::UnixTime;

use super::overlay::{Overlay, Removed};
use crate::boundary::{self, Deleted};
use crate::kinds::{Key, OnRemove, Target};
use crate::log::{self, Sequence};
use crate::state::State;
use crate::store::Live;

/// The state a commit publishes, with the records it changed and the
/// bytes of the state entries it appended.
pub(crate) struct Committed {
    pub state: State,
    pub changed: Vec<(&'static str, Key)>,
    pub bytes: u64,
}

/// Settle `overlay`'s changes in `tx`: expand their cascades, check them,
/// and append them to the log. None when they change no record.
pub(super) fn settle(
    tx: &Connection,
    mut overlay: Overlay,
    live: &Live,
) -> Result<Option<Committed>> {
    let deleted = cascade(tx, &mut overlay, live)?;
    check(tx, &overlay, live, &deleted)?;
    let base = overlay.base.clone();
    let touched = std::mem::take(&mut overlay.touched);
    let state = overlay.into_state();
    let Some(appended) = append(tx, &base, &state, touched)? else {
        return Ok(None);
    };
    let state = state.at(appended.last);
    #[cfg(any(test, feature = "test-support"))]
    crate::state::checks::after_commit(tx, &state, live)?;
    Ok(Some(Committed {
        state,
        changed: appended.changed,
        bytes: appended.bytes,
    }))
}

/// Remove what the cascades of each removed record and deleted table row
/// remove, until no removal remains unsettled, and return the deleted
/// table rows.
fn cascade(tx: &Connection, overlay: &mut Overlay, live: &Live) -> Result<Vec<Deleted>> {
    let mut deleted = Vec::new();
    loop {
        let rows = boundary::take_deleted(tx, &live.boundary)?;
        let removals = std::mem::take(&mut overlay.unsettled);
        if rows.is_empty() && removals.is_empty() {
            return Ok(deleted);
        }
        for row in &rows {
            remove_referrers(overlay, row.target(), &row.key);
        }
        for removed in removals {
            settle_removal(tx, overlay, live, &removed)?;
        }
        deleted.extend(rows);
    }
}

/// Remove what refers to `removed` with a cascade, the rows of tables
/// that do included, and journal its removal.
fn settle_removal(
    tx: &Connection,
    overlay: &mut Overlay,
    live: &Live,
    removed: &Removed,
) -> Result<()> {
    let target = Target::Kind(removed.info.name());
    remove_referrers(overlay, target, &removed.key);
    live.boundary
        .settle_referring_rows(tx, removed.info.name(), &removed.key)?;
    if let Some((space, event)) = removed.info.removal_event(&removed.record) {
        crate::journal::record_in(tx, overlay.state(), &space, event)?;
    }
    Ok(())
}

/// Remove each record whose cascading reference names `key` of `target`,
/// and clear each reference that clears instead.
fn remove_referrers(overlay: &mut Overlay, target: Target, key: &Key) {
    for (info, _, children) in referrers(overlay.state(), target, key, OnRemove::Cascade) {
        for child in children {
            overlay.remove(info, &child);
        }
    }
    for (info, at, children) in referrers(overlay.state(), target, key, OnRemove::Clear) {
        for child in children {
            let records = overlay.state().kind(info.name());
            let Some(record) = records.and_then(|records| records.get(&child)) else {
                continue;
            };
            let cleared = info.cleared(record, at);
            overlay.put(info, cleared);
        }
    }
}

/// The records of each kind whose reference, at its position among the
/// kind's references, names `key` of `target` and does `on_remove`.
fn referrers(
    state: &State,
    target: Target,
    key: &Key,
    on_remove: OnRemove,
) -> Vec<(&'static dyn crate::kinds::KindInfo, usize, Vec<Key>)> {
    let mut found = Vec::new();
    for records in state.kinds() {
        for (at, reference) in records.info.referring().iter().enumerate() {
            if reference.target != target || reference.on_remove != on_remove {
                continue;
            }
            let children = records.referring_to(at, key);
            if !children.is_empty() {
                found.push((records.info, at, children));
            }
        }
    }
    found
}

/// Refuse the changes when a record they leave breaks an invariant of its
/// kind, or a removal leaves something that refused it.
fn check(tx: &Connection, overlay: &Overlay, live: &Live, deleted: &[Deleted]) -> Result<()> {
    if let Some(undeclared) = overlay.undeclared.first() {
        bail!("{undeclared}");
    }
    let state = overlay.state();
    for (kind, key) in &overlay.touched {
        check_record(tx, state, live, kind, key)?;
    }
    for (kind, key) in &overlay.removed {
        if state
            .kind(kind)
            .is_some_and(|records| records.get(key).is_some())
        {
            continue;
        }
        refuse_referrers(state, Target::Kind(kind), key)?;
        live.boundary.refuse_referring_rows(tx, kind, key)?;
    }
    for row in deleted {
        if !boundary::row_exists(tx, row.table, row.column, &row.key)? {
            refuse_referrers(state, row.target(), &row.key)?;
        }
    }
    for (reference, key) in boundary::take_referenced(tx, &live.boundary)? {
        let kind = reference.kind;
        let exists = (state.kind(kind)).is_some_and(|records| records.get(&key).is_some());
        // A cascade may have deleted the row since it took the reference.
        if !exists && boundary::row_exists(tx, reference.table, reference.column, &key)? {
            bail!("a row refers to the {kind} {key}, which does not exist");
        }
    }
    Ok(())
}

/// Refuse a removal of `key` of `target` that a remaining record's
/// reference refuses.
fn refuse_referrers(state: &State, target: Target, key: &Key) -> Result<()> {
    if let Some((info, _, children)) = referrers(state, target, key, OnRemove::Refuse).first() {
        bail!(
            "{target} {key} cannot go while the {} {} refers to it",
            info.name(),
            children[0]
        );
    }
    Ok(())
}

/// Check the references and unique indexes of the record `key` of
/// `kind`, while the changes leave it.
fn check_record(tx: &Connection, state: &State, live: &Live, kind: &str, key: &Key) -> Result<()> {
    let Some(records) = state.kind(kind) else {
        return Ok(());
    };
    let Some(record) = records.get(key) else {
        return Ok(());
    };
    let info = records.info;
    if !live.knows(info.name()) {
        bail!(
            "this store keeps no records of kind {kind}: a test's own connection writes only \
             core's kinds, so open a store with the {} schema",
            info.schema().name
        );
    }
    let keys = info.keys(record);
    for (reference, target) in info.referring().iter().zip(&keys.references) {
        let Some(target) = target else { continue };
        let exists = match reference.target {
            Target::Kind(named) => (state.kind(named)).is_some_and(|r| r.get(target).is_some()),
            Target::Table { table, column } => boundary::row_exists(tx, table, column, target)?,
        };
        if !exists {
            bail!(
                "the {kind} {key} refers by {} to {} {target}, which does not exist",
                reference.name,
                reference.target
            );
        }
    }
    let (unique, _) = info.index_names();
    for (name, value) in unique.iter().zip(&keys.unique) {
        let Some(value) = value else { continue };
        let holders = records.indexed(name, value);
        if holders.len() > 1 {
            bail!(
                "the {kind} {key} takes {name} {value}, which the {kind} {} holds",
                (holders.iter().find(|held| *held != key)).unwrap_or(&holders[0])
            );
        }
    }
    Ok(())
}

/// The state entries a commit appended: the records they change, the last
/// entry's sequence number and the bytes their bodies take.
struct Appended {
    changed: Vec<(&'static str, Key)>,
    last: Sequence,
    bytes: u64,
}

/// Append a state entry for each record of `touched` that `state` changes
/// from `base`, with the journal event of each put whose kind names one;
/// none when they change nothing.
fn append(
    tx: &Connection,
    base: &State,
    state: &State,
    touched: std::collections::BTreeSet<(&'static str, Key)>,
) -> Result<Option<Appended>> {
    let at = UnixTime::now();
    let mut last = None;
    let mut bytes = 0;
    let mut changed = Vec::new();
    for (kind, key) in touched {
        let before = base.kind(kind).and_then(|records| records.get(&key));
        let records = state.kind(kind).expect("a touched kind is in the state");
        let info = records.info;
        let after = records.get(&key);
        let change = match (before, after) {
            (None, None) => continue,
            (Some(before), Some(after)) if Arc::ptr_eq(before, after) => continue,
            (before, Some(after)) => {
                let body = info.encode(after)?;
                if before
                    .map(|before| info.encode(before))
                    .transpose()?
                    .as_ref()
                    == Some(&body)
                {
                    continue;
                }
                if let Some((space, event)) = info.change_event(before, after) {
                    crate::journal::record_in(tx, state, &space, event)?;
                }
                log::Packed::Put(body)
            }
            (Some(_), None) => log::Packed::Remove,
        };
        let space = after.or(before).and_then(|record| info.space(record));
        let appended = log::append_state(tx, at, space.as_ref(), kind, key.as_str(), change)?;
        bytes += appended.bytes;
        last = Some(appended.sequence);
        changed.push((kind, key));
    }
    Ok(last.map(|last| Appended {
        changed,
        last,
        bytes,
    }))
}
