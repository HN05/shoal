use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::subscriptions::changes::Affected;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::workspace_records::{StoredHead, WorkspaceKind};
use shoal_store::{Key, State, Write};

use crate::{
    accesses::{Fate, Taken},
    follow_ups::{FollowUp, FollowUps},
    model::{Access, SpaceRef, WorktreeAccess, WorktreeRef, Writer, WrittenWorktree},
    notifications::AlertKind,
};

shoal_store::stored_record! {
    /// A space's access to a worktree, which goes with either.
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

/// What an access record holds: the space, the worktree, what the space
/// may do there and whether it holds the worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredAccess {
    space_id: SpaceId,
    worktree_id: WorktreeId,
    access: Access,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    hold: bool,
}

const BY_SPACE: Index<StoredAccess> = Index {
    name: "by_space",
    key: |access| Some(Key::new(access.space_id.as_str())),
};

const BY_WORKTREE: Index<StoredAccess> = Index {
    name: "by_worktree",
    key: |access| Some(Key::new(access.worktree_id.as_str())),
};

/// The key of the access of `space` to `worktree`, which a space has at
/// most one of.
pub(crate) fn key(space: &SpaceId, worktree: &WorktreeId) -> Key {
    Key::of(&[space.as_str(), worktree.as_str()])
}

/// Give `space` `access` to `worktree`, holding it when `hold`, in place of
/// any access it had.
pub fn grant(tx: &Write<'_>, space: &SpaceId, worktree: &WorktreeId, access: Access, hold: bool) {
    let record = StoredAccess {
        space_id: space.clone(),
        worktree_id: worktree.clone(),
        access,
        hold,
    };
    tx.put(&AccessWriter::new(), record);
}

/// Give `space` read access to `worktree`, which it may read already, and
/// say whether it reads it then: a space that writes the worktree keeps its
/// write access.
pub fn grant_read(tx: &Write<'_>, space: &SpaceId, worktree: &WorktreeId) -> bool {
    match access(&tx.state(), space, worktree) {
        Some(Access::Write) => false,
        Some(Access::Read) => true,
        None => {
            grant(tx, space, worktree, Access::Read, false);
            true
        }
    }
}

/// The worktrees `reader` reads that `writer` writes.
pub fn read_from(state: &State, reader: &SpaceId, writer: &SpaceId) -> Vec<WorktreeId> {
    let read = worktree_ids(state, reader, Access::Read);
    (worktree_ids(state, writer, Access::Write).into_iter())
        .filter(|worktree| read.contains(worktree))
        .collect()
}

/// End the access of `space` to `worktree`, which it may lack.
pub fn end(tx: &Write<'_>, space: &SpaceId, worktree: &WorktreeId) {
    tx.remove(&AccessWriter::new(), &key(space, worktree));
}

/// What `space` may do in `worktree`; none without access.
fn access(state: &State, space: &SpaceId, worktree: &WorktreeId) -> Option<Access> {
    let record = state.get::<AccessKind>(&key(space, worktree))?;
    Some(record.access)
}

/// The worktrees `space` has access to, by number, each with where it is.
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

/// The worktrees `space` has `access` to.
pub fn worktree_ids(state: &State, space: &SpaceId, access: Access) -> Vec<WorktreeId> {
    let index = Key::new(space.as_str());
    (state.find::<AccessKind>(&BY_SPACE, &index))
        .filter(|record| record.access == access)
        .map(|record| record.worktree_id.clone())
        .collect()
}

/// The spaces with `access` to `worktree`.
pub fn space_ids(state: &State, worktree: &WorktreeId, access: Access) -> Vec<SpaceId> {
    let index = Key::new(worktree.as_str());
    (state.find::<AccessKind>(&BY_WORKTREE, &index))
        .filter(|record| record.access == access)
        .map(|record| record.space_id.clone())
        .collect()
}

/// Each space's access to `worktree`.
pub fn accessors(state: &State, worktree: &WorktreeId) -> Vec<SpaceAccess> {
    let index = Key::new(worktree.as_str());
    (state.find::<AccessKind>(&BY_WORKTREE, &index))
        .map(|record| SpaceAccess {
            space: record.space_id.clone(),
            access: record.access,
            hold: record.hold,
        })
        .collect()
}

/// The spaces with read access to `worktree`, by name.
pub fn readers(state: &State, worktree: &WorktreeId) -> Vec<SpaceRef> {
    let ids = space_ids(state, worktree, Access::Read);
    let refs = shoal_store::tree::space_refs(state, &ids);
    crate::tree::by_name(refs.into_values().collect())
}

/// What the removal that takes `taken`, nearest the root first, does to
/// `worktree`.
pub fn fate_of(state: &State, worktree: &WorktreeId, taken: &[SpaceId]) -> Option<Fate> {
    let worker = shoal_store::spaces::worktree_row(state, worktree)
        .and_then(|row| shoal_store::spaces::worker(state, row))
        .map(|worker| worker.id.clone());
    crate::accesses::fate(worker.as_ref(), &accessors(state, worktree), &Taken(taken))
}

/// The spaces the removal of `id` takes: with `below`, every space below
/// the topmost ancestor whose removal `removing` says takes it, which may
/// lie above ancestors no removal holds yet, else `id`, as a conversion
/// takes no other space.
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

/// Refuses the removal of `id` that takes `taken` and ends the accesses to
/// `ended` when it would leave a worktree behind: one a space it leaves
/// holds while it takes the space that works there, or one whose worker is
/// gone that it takes the last holders of. No removal keeps such a worktree
/// yet.
pub fn refuse_kept(
    state: &State,
    id: &SpaceId,
    taken: &[SpaceId],
    ended: &[WorktreeId],
) -> Result<()> {
    let mut ended = ended.to_vec();
    ended.sort();
    ended.dedup();
    let shown = shoal_store::spaces::shown(state, id);
    for worktree in &ended {
        let label = || {
            (worktrees(state, std::slice::from_ref(worktree)).pop())
                .map_or_else(|| format!("worktree {worktree}"), |found| found.label())
        };
        match fate_of(state, worktree, taken) {
            Some(Fate::Held { holder }) => anyhow::bail!(
                "{} holds {}, which {shown} works in; release its hold first, then remove {shown}",
                shoal_store::spaces::shown(state, &holder),
                label()
            ),
            Some(Fate::Stranded) => anyhow::bail!(
                "{shown} holds the last access to {}, whose space is gone; Shoal cannot remove such a worktree yet",
                label()
            ),
            _ => {}
        }
    }
    Ok(())
}

/// The worktrees the spaces of `taken` have access to, whose removal ends
/// each access.
pub fn accessed_by(state: &State, taken: &[SpaceId]) -> Vec<WorktreeId> {
    (taken.iter())
        .flat_map(|space| {
            worktree_ids(state, space, Access::Read)
                .into_iter()
                .chain(worktree_ids(state, space, Access::Write))
        })
        .collect()
}

/// The worktrees `owner` holds that go from this machine with the removal
/// that takes `taken`, or its conversion or move, which ends every read
/// access to them. Returns what tells each space that had one.
pub fn end_reads_of_held(tx: &Write<'_>, owner: &SpaceId, taken: &[SpaceId]) -> Result<FollowUps> {
    let index = Key::new(owner.as_str());
    let state = tx.state();
    let held: Vec<WorktreeId> = (state.find::<AccessKind>(&BY_SPACE, &index))
        .filter(|record| record.hold)
        .map(|record| record.worktree_id.clone())
        .filter(|worktree| matches!(fate_of(&state, worktree, taken), Some(Fate::Goes { .. })))
        .collect();
    let mut told = FollowUps::default();
    for worktree in &held {
        told = told.and(end_reads(tx, worktree, owner)?);
    }
    Ok(told)
}

/// `worktree` goes from this machine with `owner`, which ends every read
/// access to it. Returns what tells each space that had one.
fn end_reads(tx: &Write<'_>, worktree: &WorktreeId, owner: &SpaceId) -> Result<FollowUps> {
    let shown = crate::store::spaces::shown(&tx.state(), owner);
    let readers = space_ids(&tx.state(), worktree, Access::Read);
    for reader in &readers {
        end(tx, reader, worktree);
    }
    let message = format!(
        "Space {shown} no longer has its worktree on this machine, so this space no longer reads it."
    );
    Ok(
        (readers.into_iter()).fold(FollowUps::default(), |told, reader| {
            told.then(FollowUp::TellAgent(
                reader,
                AlertKind::ReadEnded,
                message.clone(),
            ))
        }),
    )
}

/// The worktree `id`, with the spaces that write it, while it exists here.
pub fn written(state: &State, id: &WorktreeId) -> Option<WrittenWorktree> {
    let worktree = worktrees(state, std::slice::from_ref(id)).pop()?;
    let ids = space_ids(state, id, Access::Write);
    Some(WrittenWorktree {
        worktree,
        writers: writers(state, ids.iter()),
    })
}

/// The worktrees of `ids` that exist here.
fn worktrees(state: &State, ids: &[WorktreeId]) -> Vec<WorktreeRef> {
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

/// The spaces of `ids`, by number, as writers of a worktree.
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
