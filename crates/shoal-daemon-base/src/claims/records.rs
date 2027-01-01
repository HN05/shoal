use shoal_store::claims::{self, BY_KIND, ClaimsKind, ClaimsWriter, StoredClaim};
use shoal_store::{Key, State, Write, kind_ids};

use super::{ClaimId, ClaimKind, ClaimMode, DaemonRun, Wanted};
use crate::signals::{Wake, Wakes};

pub fn take(tx: &Write, run: &DaemonRun, wanted: &Wanted) -> Option<ClaimId> {
    if conflicts(&tx.state(), wanted) {
        return None;
    }
    let writer = ClaimsWriter::new();
    let id = ClaimId::new(kind_ids::next(tx, &writer));
    tx.put(
        &writer,
        StoredClaim {
            id,
            kind: wanted.kind,
            mode: wanted.mode,
            subjects: wanted.subjects.clone(),
            daemon_run: run.as_str().to_owned(),
        },
    );
    Some(id)
}

pub fn conflicts(state: &State, wanted: &Wanted) -> bool {
    conflicting(state, wanted).next().is_some()
}

pub(super) fn conflicting<'a>(
    state: &'a State,
    wanted: &'a Wanted,
) -> impl Iterator<Item = ClaimId> + 'a {
    holding(state, wanted.kind, &wanted.subjects)
        .filter(|held| wanted.mode.conflicts_with(held.mode))
        .map(|held| held.id)
}

pub fn release(tx: &Write, id: ClaimId) -> Wakes {
    tx.remove(&ClaimsWriter::new(), &claims::key(id));
    Wake::Claims.into()
}

pub fn release_other_runs(tx: &Write, run: &DaemonRun) -> Wakes {
    let state = tx.state();
    let earlier = (state.all::<ClaimsKind>()).filter(|claim| claim.daemon_run != run.as_str());
    for claim in earlier {
        tx.remove(&ClaimsWriter::new(), &claims::key(claim.id));
    }
    Wake::Claims.into()
}

pub fn matches(state: &State, id: ClaimId, wanted: &Wanted) -> bool {
    state
        .get::<ClaimsKind>(&claims::key(id))
        .is_some_and(|claim| {
            claim.kind == wanted.kind
                && claim.mode == wanted.mode
                && claim.subjects == wanted.subjects
        })
}

pub fn subjects(state: &State, id: ClaimId) -> Vec<String> {
    let claim = state.get::<ClaimsKind>(&claims::key(id));
    claim
        .map(|claim| claim.subjects.clone())
        .unwrap_or_default()
}

pub fn covers(state: &State, id: ClaimId, kind: ClaimKind, subject: &str) -> bool {
    (state.get::<ClaimsKind>(&claims::key(id)))
        .is_some_and(|claim| claim.kind == kind && claim.subjects.iter().any(|s| s == subject))
}

pub fn held(state: &State, kind: ClaimKind, subject: &str) -> bool {
    holding(state, kind, &[subject.to_owned()]).next().is_some()
}

pub fn held_exclusively(state: &State, kind: ClaimKind, subject: &str) -> bool {
    holding(state, kind, &[subject.to_owned()]).any(|held| held.mode == ClaimMode::Exclusive)
}

pub fn holder(state: &State, kind: ClaimKind, subject: &str) -> Option<ClaimId> {
    (holding(state, kind, &[subject.to_owned()]))
        .map(|held| held.id)
        .min()
}

fn holding<'s>(
    state: &'s State,
    kind: ClaimKind,
    subjects: &'s [String],
) -> impl Iterator<Item = &'s StoredClaim> {
    (state.find::<ClaimsKind>(&BY_KIND, &Key::new(kind.as_str())))
        .filter(|claim| claim.subjects.iter().any(|held| subjects.contains(held)))
}
