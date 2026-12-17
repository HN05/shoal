use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    code::{CodeAt, CodeState},
    edits::{Counted, Edit, EditAuthor, EditDiff, EditEntry, EditKind, Hunk},
};
use shoal_refs::CommitId;
use shoal_store::{Read, State};
use shoal_store::{
    Write,
    log::{self, Change, NewEntry},
};

use super::destination::{Assignment, EditCheck, EditThread, RemoteThread};
use crate::daemon::Records;
use crate::time::UnixTime;
use body::StoredEntry;
use index::Indexed;
pub use loading::EditBodies;
use loading::Loaded;
pub(crate) use loading::{Bodies, FromLog};
pub(super) use loading::{Names, Recorded};

mod body;
mod index;
mod loading;
mod numbering;
mod posts;
mod retention;
mod states;
mod switches;

pub(crate) use index::EntryKind;
pub(crate) use numbering::NumberingKind;
pub(crate) use posts::PointerKind;
pub(crate) use posts::of_posts;
pub use posts::point;
pub use retention::{expire, forget_space};
pub(crate) use states::StateKind;
pub(super) use switches::current_thread;
pub(crate) use switches::drop_stale_switches;
pub(super) use switches::switch;
pub(crate) use switches::{SwitchKind, works_for};

#[derive(Debug, Clone)]
pub(super) struct NewEdit {
    pub author: EditAuthor,
    pub kind: EditKind,
    pub path: String,
    pub hunk: Option<Hunk>,
    pub blob: Option<String>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone)]
pub(super) struct Made {
    pub space_id: SpaceId,
    pub repository_id: RepositoryId,
    pub commit: Option<CommitId>,
    pub at: UnixTime,
}

pub(super) fn insert(
    tx: &Write<'_>,
    outside: &dyn Records,
    made: &Made,
    edits: &[NewEdit],
    check: EditCheck,
) -> Result<Vec<Edit>> {
    if edits.is_empty() {
        return Ok(Vec::new());
    }
    let (turn, execution) = outside.turns().agent_turn(&tx.state(), &made.space_id);
    let thread = destination(tx, &made.space_id, check)?;
    let local = thread.as_ref().and_then(EditThread::local);
    let mut recorded = record(tx, made, (turn, execution), local, edits)?;
    if let Some(EditThread::Remote(remote)) = thread {
        assign_remote(tx, &mut recorded, remote);
    }
    protocol(&tx.read(), &recorded)
}

fn destination(tx: &Write<'_>, space: &SpaceId, check: EditCheck) -> Result<Option<EditThread>> {
    match check.assignment(current_thread(&tx.state(), space)) {
        Assignment::Assign(thread) => Ok(Some(thread)),
        Assignment::Clear => {
            switch(tx, space, None)?;
            Ok(None)
        }
        Assignment::Skip => Ok(None),
    }
}

fn assign_remote(tx: &Write<'_>, edits: &mut [Recorded], remote: RemoteThread) {
    for edit in edits
        .iter_mut()
        .filter(|edit| edit.author != EditAuthor::Others)
    {
        edit.thread = Some(EditThread::Remote(remote.clone()));
        states::write(tx, &edit.space, edit.number, edit.stated());
    }
}

/// They are one entry, or several in number order when their lines would not
/// fit one.
pub(super) fn record(
    tx: &Write<'_>,
    made: &Made,
    (turn, execution): (Option<i64>, Option<ExecutionId>),
    thread: Option<i64>,
    edits: &[NewEdit],
) -> Result<Vec<Recorded>> {
    let mut first = numbering::reserve(tx, &made.space_id, u32::try_from(edits.len())?);
    let mut recorded = Vec::new();
    for part in body::parts(edits, body::ENTRY_BYTES) {
        let call = (turn, execution.clone());
        recorded.extend(record_entry(tx, made, call, thread, part, first)?);
        first += u32::try_from(part.len())?;
    }
    Ok(recorded)
}

fn record_entry(
    tx: &Write<'_>,
    made: &Made,
    (turn, execution): (Option<i64>, Option<ExecutionId>),
    thread: Option<i64>,
    edits: &[NewEdit],
    first: u32,
) -> Result<Vec<Recorded>> {
    let count = u32::try_from(edits.len())?;
    let body = StoredEntry::of(turn, execution, made.commit.clone(), edits, first, thread);
    let sequence = log::append(
        tx,
        &NewEntry {
            at: made.at,
            space: Some(&made.space_id),
            thread: body.header_thread(),
            change: Change::Edit(&body),
        },
    )?;
    let indexed = Indexed {
        sequence,
        space: made.space_id.clone(),
        repository: made.repository_id.clone(),
        first,
        last: first + count - 1,
        thread: body.thread(),
        made_at: made.at,
        blobs: body.blobs(),
    };
    index::insert(tx, indexed.clone());
    let loaded = Loaded {
        indexed,
        at: made.at,
        body,
    };
    Ok(loaded.recorded(&HashMap::new()))
}

pub(super) fn protocol(db: &Read<'_>, edits: &[Recorded]) -> Result<Vec<Edit>> {
    let mut names = Names::new(db);
    edits.iter().map(|edit| edit.edit(&mut names)).collect()
}

pub(super) fn named(read: &Read<'_>, named: &[(SpaceId, u32)]) -> Result<Vec<Recorded>> {
    (found(read, named)?.into_iter().zip(named))
        .map(|(edit, (_, number))| {
            edit.ok_or_else(|| anyhow::anyhow!("no edit {number} in that space"))
        })
        .collect()
}

fn found(read: &Read<'_>, named: &[(SpaceId, u32)]) -> Result<Vec<Option<Recorded>>> {
    let mut holding = BTreeMap::new();
    for (space, number) in named {
        if let Some(indexed) = index::holding(read.state(), space, *number) {
            holding.entry(indexed.sequence).or_insert(indexed);
        }
    }
    let loaded: HashMap<(SpaceId, u32), Recorded> =
        (loading::load(read, holding.into_values().collect())?.into_iter())
            .map(|edit| ((edit.space.clone(), edit.number), edit))
            .collect();
    Ok(named.iter().map(|key| loaded.get(key).cloned()).collect())
}

pub(super) fn restate(tx: &Write<'_>, edits: &[Recorded]) {
    for edit in edits {
        states::write(tx, &edit.space, edit.number, edit.stated());
    }
}

const LATEST: usize = 200;

pub(super) fn latest<T>(
    read: &Read<'_>,
    space: &SpaceId,
    map: fn(&Recorded, &mut Names<'_>) -> Result<T>,
) -> Result<Vec<T>> {
    let newest = index::newest(read.state(), space, LATEST as u32);
    let edits = loading::load(read, newest)?;
    let skipped = edits.len().saturating_sub(LATEST);
    shown(read, &edits[skipped..], map)
}

pub(super) fn of_thread<T>(
    read: &Read<'_>,
    thread: i64,
    since: Option<UnixTime>,
    map: fn(&Recorded, &mut Names<'_>) -> Result<T>,
) -> Result<Vec<T>> {
    let edits = of_threads(read, &[thread], &mut FromLog)?;
    let made = edits.into_iter().filter(|edit| {
        edit.thread == Some(EditThread::Local(thread))
            && since.is_none_or(|since| edit.made_at >= since)
    });
    shown(read, &made.collect::<Vec<_>>(), map)
}

fn of_threads(read: &Read<'_>, threads: &[i64], bodies: &mut dyn Bodies) -> Result<Vec<Recorded>> {
    let edits = loading::load_with(read, index::of_threads(read.state(), threads), bodies)?;
    let kept = edits
        .into_iter()
        .filter(|edit| matches!(&edit.thread, Some(EditThread::Local(id)) if threads.contains(id)));
    Ok(kept.collect())
}

fn shown<T>(
    db: &Read<'_>,
    edits: &[Recorded],
    map: fn(&Recorded, &mut Names<'_>) -> Result<T>,
) -> Result<Vec<T>> {
    let mut names = Names::new(db);
    edits.iter().map(|edit| map(edit, &mut names)).collect()
}

pub(super) fn edit(edit: &Recorded, names: &mut Names<'_>) -> Result<Edit> {
    edit.edit(names)
}

pub(super) fn diff(edit: &Recorded, names: &mut Names<'_>) -> Result<EditDiff> {
    edit.diff(names)
}

pub(crate) fn entries(
    read: &Read<'_>,
    threads: &[i64],
    posts: &HashMap<i64, Vec<UnixTime>>,
    bodies: &mut dyn Bodies,
) -> Result<HashMap<i64, Vec<EditEntry>>> {
    let mut names = Names::new(read);
    let mut by_thread: HashMap<i64, Vec<Counted>> = HashMap::new();
    for edit in of_threads(read, threads, bodies)? {
        let Some(EditThread::Local(thread)) = edit.thread else {
            continue;
        };
        let counted = Counted::from(&edit.edit(&mut names)?);
        by_thread.entry(thread).or_default().push(counted);
    }
    Ok((by_thread.into_iter())
        .map(|(thread, edits)| {
            let times = posts.get(&thread).map_or(&[][..], Vec::as_slice);
            (thread, shoal_protocol::edits::entries(edits, times))
        })
        .collect())
}

pub(crate) struct EditStep {
    pub space: SpaceId,
    pub number: u32,
    pub from: CodeAt,
    pub latest: CodeAt,
    pub state: CodeState,
}

/// Leaves an edit whose lines were followed from elsewhere meanwhile; whether
/// each moved, in order.
pub(crate) fn follow(tx: &Write<'_>, steps: &[EditStep]) -> Result<Vec<bool>> {
    let named: Vec<(SpaceId, u32)> = (steps.iter())
        .map(|step| (step.space.clone(), step.number))
        .collect();
    let mut moved = Vec::new();
    for (step, edit) in steps.iter().zip(found(&tx.read(), &named)?) {
        let Some(mut edit) = edit.filter(|edit| {
            crate::code::records::followed_from(
                &edit.latest.path,
                edit.latest.blob.as_ref(),
                &step.from,
            )
        }) else {
            moved.push(false);
            continue;
        };
        (edit.latest, edit.state) = (step.latest.clone(), step.state);
        restate(tx, &[edit]);
        moved.push(true);
    }
    Ok(moved)
}

pub(crate) fn kept_blobs(state: &State, space: &SpaceId) -> Vec<String> {
    let mut blobs = index::blobs_of_space(state, space);
    blobs.extend(states::blobs_of_space(state, space));
    blobs
}

pub(crate) fn spaces_in(state: &State, repository: &RepositoryId) -> Vec<SpaceId> {
    index::spaces_in(state, repository)
}

#[cfg(any(test, feature = "test-support"))]
pub fn every(read: &Read<'_>) -> Result<Vec<Edit>> {
    let edits = loading::load(read, index::every(read.state()))?;
    protocol(read, &edits)
}

#[cfg(test)]
pub(super) fn entry_ranges(state: &State, space: &SpaceId) -> Vec<(u32, u32)> {
    (index::of_space(state, space).into_iter())
        .map(|entry| (entry.first, entry.last))
        .collect()
}

#[cfg(any(test, feature = "test-support"))]
pub fn backdate(tx: &Write<'_>, space: &SpaceId, at: UnixTime) -> Result<()> {
    for entry in index::of_space(&tx.state(), space) {
        index::insert(
            tx,
            Indexed {
                made_at: at,
                ..entry
            },
        );
    }
    Ok(())
}
