use anyhow::Result;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::callers::reach::worktrees::SpaceAccess;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::among::Among;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, Read, State, Write};

use crate::{
    follow_ups::{FollowUp, FollowUps},
    model::{Access, SpaceRef, WorktreeAccess, WorktreeRef, Writer},
    notifications::AlertKind,
};

shoal_store::stored_record! {
    /// A space's access to a worktree, which goes with either.
    pub(crate) AccessKind(StoredAccess) kind worktree_accesses {
        const REFERENCES: &'static [Reference<StoredAccess>] = &[
            Reference::table(
                "space",
                ("spaces", "id"),
                |access| Some(Key::new(access.space_id.as_str())),
                OnRemove::Cascade,
            ),
            Reference::table(
                "worktree",
                ("workspaces", "id"),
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
pub fn of(db: &Read<'_>, space: &SpaceId) -> Result<Vec<WorktreeAccess>> {
    let index = Key::new(space.as_str());
    let records: Vec<StoredAccess> = (db.state().find::<AccessKind>(&BY_SPACE, &index))
        .cloned()
        .collect();
    let ids: Vec<WorktreeId> = records
        .iter()
        .map(|record| record.worktree_id.clone())
        .collect();
    let worktrees = worktrees(db, &Among::new(&ids))?;
    let writing: Vec<(WorktreeId, Vec<SpaceId>)> = (ids.into_iter())
        .map(|id| {
            let writers = space_ids(db.state(), &id, Access::Write);
            (id, writers)
        })
        .collect();
    let all_writers = writing.iter().flat_map(|(_, writers)| writers);
    let writers = self::writers(db, &Among::new(all_writers))?;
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
    Ok(accesses)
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
pub fn readers(db: &Read<'_>, worktree: &WorktreeId) -> Result<Vec<SpaceRef>> {
    let ids = space_ids(db.state(), worktree, Access::Read);
    Ok(crate::tree::by_name(space_refs(db, &Among::new(&ids))?))
}

/// The worktrees `owner` holds go from this machine with it, by its
/// removal, conversion or move, which ends every read access to them.
/// Returns what tells each space that had one.
pub fn end_reads_of_held(tx: &Write<'_>, owner: &SpaceId) -> Result<FollowUps> {
    let index = Key::new(owner.as_str());
    let held: Vec<WorktreeId> = (tx.state().find::<AccessKind>(&BY_SPACE, &index))
        .filter(|record| record.hold)
        .map(|record| record.worktree_id.clone())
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
    let shown = crate::store::spaces::shown(tx, owner)?;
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

/// The worktrees `among` names that exist here.
fn worktrees(db: &Connection, among: &Among<WorktreeId>) -> Result<Vec<WorktreeRef>> {
    let sql = format!(
        "SELECT id,worktree_number,path,branch FROM workspaces WHERE {}",
        Among::condition("id")
    );
    let mut statement = db.prepare_cached(&sql)?;
    let rows = statement.query_map([among], |row| {
        Ok(WorktreeRef {
            id: row.get("id")?,
            number: row.get("worktree_number")?,
            path: row.get::<_, String>("path")?.into(),
            branch: row.get("branch")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The spaces `among` names, by number, as writers of a worktree.
fn writers(db: &Connection, among: &Among) -> Result<Vec<Writer>> {
    let sql = format!(
        "SELECT id,number,record FROM spaces WHERE {} ORDER BY number",
        Among::condition("id")
    );
    let mut statement = db.prepare_cached(&sql)?;
    let rows = statement.query_map([among], |row| {
        Ok(Writer {
            id: row.get("id")?,
            number: row.get("number")?,
            name: shoal_store::space_records::name(row, "record")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn space_refs(db: &Connection, among: &Among) -> Result<Vec<SpaceRef>> {
    let sql = format!(
        "SELECT {} FROM spaces LEFT JOIN workspaces USING(id) WHERE {}",
        shoal_store::tree::SPACE_REF_COLUMNS,
        Among::condition("spaces.id")
    );
    let mut statement = db.prepare_cached(&sql)?;
    let rows = statement.query_map([among], shoal_store::tree::space_ref)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
