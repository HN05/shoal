use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::subscriptions::changes::Affected;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::workspace_records::{StoredHead, WorkspaceKind};
use shoal_store::{Key, State, Write};

use crate::{
    accesses::{Fate, Taken},
    daemon::Records,
    follow_ups::FollowUps,
    model::{Access, SpaceRef, WorktreeAccess, WorktreeHold, WorktreeRef, Writer, WrittenWorktree},
    notifications::AlertKind,
    replicas::records::copy_of,
};

shoal_store::stored_record! {
    pub(crate) AccessKind(StoredAccess) kind worktree_accesses {
        const REFERENCES: &'static [Reference<StoredAccess>] = &[
            Reference::kind::<shoal_store::space_records::SpaceKind>("space",
                |access| Some(Key::new(access.space_id.as_str())),
                OnRemove::Cascade,
            ),
            Reference::kind::<shoal_store::workspace_records::WorkspaceKind>("worktree",
                |access| Some(Key::new(access.worktree_id.as_str())),
                OnRemove::Cascade,
            ),
        ];
        const INDEXES: &'static [Index<StoredAccess>] = &[BY_SPACE, BY_WORKTREE];

        fn key(access: &StoredAccess) -> Key {
            key(&access.space_id, &access.worktree_id)
        }

        fn space(access: &StoredAccess) -> Option<SpaceId> {
            Some(access.space_id.clone())
        }

        fn affects(_state: &State, access: &StoredAccess) -> Vec<Affected> {
            vec![Affected::Space(access.space_id.clone()), Affected::Worktree(access.worktree_id.clone())]
        }
    }
    schema = crate::SCHEMA;
    writer = AccessWriter;
    samples = tests::accesses();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredAccess {
    pub(crate) space_id: SpaceId,
    worktree_id: WorktreeId,
    pub(crate) access: Access,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) hold: Option<WorktreeHold>,
}

const BY_SPACE: Index<StoredAccess> = Index {
    name: "by_space",
    key: |access| Some(Key::new(access.space_id.as_str())),
};

const BY_WORKTREE: Index<StoredAccess> = Index {
    name: "by_worktree",
    key: |access| Some(Key::new(access.worktree_id.as_str())),
};

pub(crate) fn key(space: &SpaceId, worktree: &WorktreeId) -> Key {
    Key::of(&[space.as_str(), worktree.as_str()])
}

pub fn grant(
    tx: &Write<'_>,
    space: &SpaceId,
    worktree: &WorktreeId,
    access: Access,
    hold: Option<WorktreeHold>,
) {
    let record = StoredAccess {
        space_id: space.clone(),
        worktree_id: worktree.clone(),
        access,
        hold,
    };
    tx.put(&AccessWriter::new(), record);
}

pub fn grant_read(tx: &Write<'_>, space: &SpaceId, worktree: &WorktreeId) -> bool {
    match access(&tx.state(), space, worktree) {
        Some(Access::Write) => false,
        Some(Access::Read) => true,
        None => {
            grant(tx, space, worktree, Access::Read, None);
            true
        }
    }
}

pub fn read_from(state: &State, reader: &SpaceId, writer: &SpaceId) -> Vec<WorktreeId> {
    let read = worktree_ids(state, reader, Access::Read);
    (worktree_ids(state, writer, Access::Write).into_iter())
        .filter(|worktree| read.contains(worktree))
        .collect()
}

pub fn end(tx: &Write<'_>, space: &SpaceId, worktree: &WorktreeId) {
    tx.remove(&AccessWriter::new(), &key(space, worktree));
}

pub fn access(state: &State, space: &SpaceId, worktree: &WorktreeId) -> Option<Access> {
    let record = state.get::<AccessKind>(&key(space, worktree))?;
    Some(record.access)
}

pub fn of(state: &State, space: &SpaceId) -> Vec<WorktreeAccess> {
    let index = Key::new(space.as_str());
    let records: Vec<StoredAccess> = (state.find::<AccessKind>(&BY_SPACE, &index))
        .cloned()
        .collect();
    let ids: Vec<WorktreeId> = records
        .iter()
        .map(|record| record.worktree_id.clone())
        .collect();
    let worktrees = worktrees(state, &ids);
    let writing: Vec<(WorktreeId, Vec<SpaceId>)> = (ids.into_iter())
        .map(|id| {
            let writers = space_ids(state, &id, Access::Write);
            (id, writers)
        })
        .collect();
    let all_writers = writing.iter().flat_map(|(_, writers)| writers);
    let writers = self::writers(state, all_writers);
    let writers_of = |worktree: &WorktreeId| -> Vec<Writer> {
        let ids = (writing.iter())
            .find(|(id, _)| id == worktree)
            .map(|(_, ids)| ids);
        (writers.iter())
            .filter(|writer| ids.is_some_and(|ids| ids.contains(&writer.id)))
            .cloned()
            .collect()
    };
    let mut accesses: Vec<WorktreeAccess> = (records.into_iter())
        .filter_map(|record| {
            let worktree = worktrees
                .iter()
                .find(|found| found.id == record.worktree_id)?;
            Some(WorktreeAccess {
                worktree: worktree.clone(),
                access: record.access,
                hold: record.hold,
                writers: writers_of(&record.worktree_id),
            })
        })
        .collect();
    accesses.sort_by_key(|access| access.worktree.number);
    accesses
}

pub fn worktree_ids(state: &State, space: &SpaceId, access: Access) -> Vec<WorktreeId> {
    let index = Key::new(space.as_str());
    (state.find::<AccessKind>(&BY_SPACE, &index))
        .filter(|record| record.access == access)
        .map(|record| record.worktree_id.clone())
        .collect()
}

pub fn writing_their_worktrees(state: &State) -> std::collections::HashSet<SpaceId> {
    (state.all::<AccessKind>())
        .filter(|record| record.access == Access::Write)
        .filter(|record| {
            let space = shoal_store::spaces::space(state, &record.space_id);
            space.and_then(|space| space.worktree.as_ref()) == Some(&record.worktree_id)
        })
        .map(|record| record.space_id.clone())
        .collect()
}

pub fn space_ids(state: &State, worktree: &WorktreeId, access: Access) -> Vec<SpaceId> {
    let index = Key::new(worktree.as_str());
    (state.find::<AccessKind>(&BY_WORKTREE, &index))
        .filter(|record| record.access == access)
        .map(|record| record.space_id.clone())
        .collect()
}

pub fn accessors(state: &State, worktree: &WorktreeId) -> Vec<SpaceAccess> {
    (stored_of(state, worktree).into_iter())
        .map(|record| SpaceAccess {
            space: record.space_id,
            access: record.access,
            hold: record.hold.is_some(),
        })
        .collect()
}

pub(crate) fn stored_of(state: &State, worktree: &WorktreeId) -> Vec<StoredAccess> {
    let index = Key::new(worktree.as_str());
    (state.find::<AccessKind>(&BY_WORKTREE, &index))
        .cloned()
        .collect()
}

pub fn readers(state: &State, worktree: &WorktreeId) -> Vec<SpaceRef> {
    let ids = space_ids(state, worktree, Access::Read);
    let refs = shoal_store::tree::space_refs(state, &ids);
    crate::tree::by_name(refs.into_values().collect())
}

pub fn fate_of(state: &State, worktree: &WorktreeId, taken: &[SpaceId]) -> Option<Fate> {
    let worker = shoal_store::spaces::worktree_row(state, worktree)
        .and_then(|row| shoal_store::spaces::worker(state, row))
        .map(|worker| worker.id.clone());
    let copy = crate::replicas::records::copy_of(state, worktree);
    let kept = (copy, worker.as_ref());
    crate::accesses::fate(kept, &accessors(state, worktree), &Taken(taken))
}

pub fn taken_with(
    state: &State,
    id: &SpaceId,
    removing: impl Fn(&SpaceId) -> bool,
    below: bool,
) -> Vec<SpaceId> {
    if !below {
        return vec![id.clone()];
    }
    let ancestors = shoal_store::tree::ancestors(state, id);
    let enclosing = (ancestors.into_iter())
        .map(|ancestor| ancestor.id)
        .filter(|ancestor| removing(ancestor))
        .last();
    shoal_store::tree::subtree(state, enclosing.as_ref().unwrap_or(id))
}

pub fn reached_by(state: &State, space: &SpaceId) -> Vec<WorktreeId> {
    let index = Key::new(space.as_str());
    let mut reached: Vec<WorktreeId> = (state.find::<AccessKind>(&BY_SPACE, &index))
        .map(|record| record.worktree_id.clone())
        .chain(shoal_store::spaces::worktree_of(state, space))
        .collect();
    reached.sort();
    reached.dedup();
    reached
}

pub fn taken_by_step(
    state: &State,
    id: &SpaceId,
    taken: &[SpaceId],
    reached: &[WorktreeId],
) -> Vec<WorktreeId> {
    (reached.iter())
        .filter(|worktree| {
            matches!(fate_of(state, worktree, taken), Some(Fate::Goes { with }) if with == *id)
        })
        .cloned()
        .collect()
}

pub fn refuse_moving_held(state: &State, id: &SpaceId, taken: &[SpaceId]) -> Result<()> {
    let Some(worktree) = shoal_store::spaces::worktree_of(state, id) else {
        return Ok(());
    };
    if fate_of(state, &worktree, taken) != Some(Fate::Stays) {
        return Ok(());
    }
    let holder = (accessors(state, &worktree).into_iter())
        .find(|access| access.hold && !taken.contains(&access.space));
    let (label, shown) = (
        label(state, &worktree),
        shoal_store::spaces::shown(state, id),
    );
    match holder {
        Some(holder) => anyhow::bail!(
            "{} holds {label}, which {shown} works in, and a move cannot take it along; release its hold first, then move {shown}",
            shoal_store::spaces::shown(state, &holder.space)
        ),
        None => anyhow::bail!(
            "{label}, which {shown} works in, stays here; a move cannot take it along"
        ),
    }
}

/// The space's step holds each worktree its removal record takes, so one it
/// does not hold is refused: a concurrent removal of its worker or another
/// holder that ended first would leave it with no one.
pub fn leave(
    tx: &Write<'_>,
    id: &SpaceId,
    taken: &[SpaceId],
    reached: &[WorktreeId],
) -> Result<Vec<WorktreeId>> {
    let state = tx.state();
    let mut going = Vec::new();
    for worktree in reached.iter().cloned() {
        match fate_of(&state, &worktree, taken) {
            Some(Fate::Goes { with }) if with == *id => {
                let removing = shoal_store::spaces::worktree_row(&state, &worktree)
                    .is_some_and(|row| row.state == crate::state::WorkspaceState::Removing);
                anyhow::ensure!(
                    removing,
                    "{} would leave {} with no space that works there or holds it, since another removal ended meanwhile; remove {} again",
                    shoal_store::spaces::shown(&state, id),
                    label(&state, &worktree),
                    shoal_store::spaces::shown(&state, id),
                );
                going.push(worktree);
            }
            _ => end(tx, id, &worktree),
        }
    }
    Ok(going)
}

/// Tell each space with access to a worktree that the removal of `owner`,
/// taking the spaces `taken`, takes from `reached` that the access ended.
pub fn tell_of_going(
    tx: &Write<'_>,
    records: &dyn Records,
    owner: &SpaceId,
    taken: &[SpaceId],
    reached: &[WorktreeId],
) -> Result<FollowUps> {
    let told = told_of_going(&tx.state(), owner, taken, reached);
    tell_readers(tx, records, told)
}

/// Tell each space with access to `worktree` but `caller` that its removal
/// for every space ended the access.
pub fn tell_of_removal(
    tx: &Write<'_>,
    records: &dyn Records,
    worktree: &WorktreeId,
    caller: Option<&SpaceId>,
) -> Result<FollowUps> {
    let told = told_of_removal(&tx.state(), worktree, caller);
    tell_readers(tx, records, told)
}

/// Tell each space with access to the replica `worktree` that its home lost
/// the worktree, and `why` the replica stays.
pub(crate) fn tell_of_kept_replica(
    tx: &Write<'_>,
    records: &dyn Records,
    worktree: &WorktreeId,
    why: &str,
) -> Result<FollowUps> {
    let state = tx.state();
    let label = label(&state, worktree);
    let message = format!(
        "{label} went from its home machine. This machine's replica of it could not be removed: {why}. Once that is settled, Shoal removes the replica."
    );
    let told = (accessors(&state, worktree).into_iter())
        .map(|access| (access.space, message.clone()))
        .collect();
    tell_readers(tx, records, told)
}

fn tell_readers(
    tx: &Write<'_>,
    records: &dyn Records,
    told: Vec<(SpaceId, String)>,
) -> Result<FollowUps> {
    told.into_iter()
        .try_fold(FollowUps::default(), |follow_ups, (reader, message)| {
            let alert = NewAlert::shoal(AlertKind::ReadEnded, About::default(), message);
            Ok(follow_ups.and(crate::alerting::tell_agent(tx, records, &reader, &alert)?))
        })
}

fn told_of_going(
    state: &State,
    owner: &SpaceId,
    taken: &[SpaceId],
    reached: &[WorktreeId],
) -> Vec<(SpaceId, String)> {
    let shown = shoal_store::spaces::shown(state, owner);
    let mut told = Vec::new();
    for worktree in taken_by_step(state, owner, taken, reached) {
        let message = format!(
            "{} went with the removal of {shown}, so this space no longer has access to it.",
            label(state, &worktree)
        );
        let readers = accessors(state, &worktree).into_iter();
        let staying = readers.filter(|access| !taken.contains(&access.space));
        told.extend(staying.map(|access| (access.space, message.clone())));
    }
    told
}

fn told_of_removal(
    state: &State,
    worktree: &WorktreeId,
    caller: Option<&SpaceId>,
) -> Vec<(SpaceId, String)> {
    let message = format!(
        "{} was removed for every space, so this space no longer has access to it.",
        label(state, worktree)
    );
    let readers = accessors(state, worktree).into_iter();
    let others = readers.filter(|access| Some(&access.space) != caller);
    others
        .map(|access| (access.space, message.clone()))
        .collect()
}

pub fn acting_in(
    state: &State,
    worktree: &WorktreeId,
    preferred: Option<&SpaceId>,
) -> Option<SpaceId> {
    let accessors = accessors(state, worktree);
    let preferred =
        preferred.filter(|preferred| accessors.iter().any(|access| access.space == **preferred));
    preferred
        .cloned()
        .or_else(|| accessors.into_iter().next().map(|access| access.space))
}

pub fn setting_up(
    state: &State,
    worktree: &WorktreeId,
    preferred: Option<&SpaceId>,
) -> Option<SpaceId> {
    let (accessors, copy) = (accessors(state, worktree), copy_of(state, worktree));
    let prepares = |access: &SpaceAccess| copy.prepared_with(access.access);
    let preferred = preferred.filter(|preferred| {
        (accessors.iter()).any(|access| access.space == **preferred && prepares(access))
    });
    if let Some(preferred) = preferred {
        return Some(preferred.clone());
    }
    if let Some(worker) = shoal_store::spaces::working_in(state, worktree).next() {
        return Some(worker.id.clone());
    }
    (accessors.into_iter())
        .find(|access| prepares(access) && copy.kept_by(access))
        .map(|access| access.space)
}

pub(crate) fn label(state: &State, worktree: &WorktreeId) -> String {
    (worktrees(state, std::slice::from_ref(worktree)).pop())
        .map_or_else(|| format!("worktree {worktree}"), |found| found.label())
}

pub fn written(state: &State, id: &WorktreeId) -> Option<WrittenWorktree> {
    let worktree = worktrees(state, std::slice::from_ref(id)).pop()?;
    let ids = space_ids(state, id, Access::Write);
    Some(WrittenWorktree {
        worktree,
        writers: writers(state, ids.iter()),
    })
}

pub(crate) fn worktrees(state: &State, ids: &[WorktreeId]) -> Vec<WorktreeRef> {
    (ids.iter())
        .filter_map(|id| {
            let workspace = state.get::<WorkspaceKind>(&Key::new(id.as_str()))?;
            Some(WorktreeRef {
                id: id.clone(),
                number: workspace.worktree_number,
                path: workspace.path.clone(),
                branch: match &workspace.head {
                    StoredHead::Branch(branch) => Some(branch.clone()),
                    StoredHead::Commit { .. } => None,
                },
            })
        })
        .collect()
}

fn writers<'a>(state: &State, ids: impl Iterator<Item = &'a SpaceId>) -> Vec<Writer> {
    let mut writers: Vec<Writer> = ids
        .filter_map(|id| {
            let space = shoal_store::spaces::space(state, id)?;
            Some(Writer {
                id: id.clone(),
                number: space.number.unwrap_or_default(),
                name: space.record.name.clone(),
            })
        })
        .collect();
    writers.sort_by_key(|writer| writer.number);
    writers.dedup_by(|a, b| a.id == b.id);
    writers
}

#[cfg(test)]
mod tests;
