//! The record of each space's row: its name, mode and creation time, which
//! the journal and most subsystems read. `shoal-spaces` writes it.
use rusqlite::Row;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::config::modes::ModeName;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::time::UnixTime;

use std::collections::BTreeMap;
use std::path::PathBuf;

use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::SpaceTask;

use crate::kinds::{Index, OnRemove, Reference};
use crate::records::Json;
use crate::repositories::RepositoryKind;
use crate::workspace_records::WorkspaceKind;
use crate::{Key, State};
use shoal_protocol::subscriptions::changes::Affected;

pub struct ChangedIdentity;

impl crate::watches::Route for ChangedIdentity {
    type Source = SpaceKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let old = before
            .get::<SpaceKind>(key)
            .map(|space| (&space.record.name, space.number));
        let new = after
            .get::<SpaceKind>(key)
            .map(|space| (&space.record.name, space.number));
        (old != new).then(|| key.clone()).into_iter().collect()
    }
}

pub struct ChangedNumbers;

impl crate::watches::Route for ChangedNumbers {
    type Source = SpaceKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let number = |state: &State| state.get::<SpaceKind>(key).and_then(|space| space.number);
        (number(before) != number(after))
            .then(|| key.clone())
            .into_iter()
            .collect()
    }
}

crate::stored_record! {
    /// What a space's row keeps beside its keys and where it runs.
    pub SpaceRecord(StoredSpace) in spaces.record;
    samples = tests::spaces();
}

crate::stored_record! {
    /// A space: where it runs, the number people select it by, and its
    /// record. Core keeps the spaces, which every subsystem's records name,
    /// and `shoal-spaces` alone writes them.
    pub SpaceKind(SpaceRow) kind spaces {
        const REFERENCES: &'static [Reference<SpaceRow>] = &[REPOSITORY, WORKTREE, PARENT_LINK];
        const UNIQUE: &'static [Index<SpaceRow>] = &[BY_NUMBER];
        const INDEXES: &'static [Index<SpaceRow>] = &[BY_REPOSITORY, BY_WORKTREE];

        fn key(space: &SpaceRow) -> Key {
            Key::new(space.id.as_str())
        }

        fn space(space: &SpaceRow) -> Option<SpaceId> {
            Some(space.id.clone())
        }

        fn built_in() -> Vec<SpaceRow> {
            vec![
                built_in(SpaceId::ROOT, Some(SpaceNumber::default()), "user", "root"),
                built_in(SpaceId::SYSTEM, None, "system", "system"),
            ]
        }

        fn affects(state: &State, space: &SpaceRow) -> Vec<Affected> {
            let family = crate::tree::children(state, &space.id).into_iter();
            let parent = crate::parent_records::link(state, &space.id).map(|link| link.parent_id.clone());
            let family = family.chain(parent).map(Affected::Space);
            [Affected::Members(space.id.clone())].into_iter().chain(family).collect()
        }
    }
    schema = crate::CORE;
    writer = pub SpaceWriter;
    samples = tests::space_rows();
}

/// The built-in space `id`, which lists leave out.
fn built_in(id: &str, number: Option<SpaceNumber>, name: &str, mode: &str) -> SpaceRow {
    SpaceRow {
        id: SpaceId::from(id.to_owned()),
        repository_id: None,
        number,
        narrowing: BTreeMap::new(),
        root_dir: None,
        worktree: None,
        disposable: false,
        task: None,
        record: StoredSpace {
            labels: Default::default(),
            name: SpaceName::from(name.to_owned()),
            mode: Some(ModeName::from(mode)),
            created_at: UnixTime::from_seconds(0),
            hidden: true,
            agent_started: false,
        },
    }
}

/// A space goes with its repository.
const REPOSITORY: Reference<SpaceRow> = Reference::kind::<RepositoryKind>(
    "repository",
    |space| (space.repository_id.as_ref()).map(|id| Key::new(id.as_str())),
    OnRemove::Cascade,
);

/// A space whose worktree goes works there no more.
const WORKTREE: Reference<SpaceRow> = Reference::kind_cleared::<WorkspaceKind>(
    "worktree",
    |space| (space.worktree.as_ref()).map(|id| Key::new(id.as_str())),
    |space| SpaceRow {
        worktree: None,
        ..space.clone()
    },
);

/// The spaces whose agents work in each worktree.
pub const BY_WORKTREE: Index<SpaceRow> = Index {
    name: "by_worktree",
    key: |space| (space.worktree.as_ref()).map(|id| Key::new(id.as_str())),
};

const PARENT_LINK: Reference<SpaceRow> = Reference::kind::<crate::parent_records::ParentKind>(
    "parent_link",
    |space| (!space.id.is_root()).then(|| Key::new(space.id.as_str())),
    OnRemove::Refuse,
);

/// The space each number selects.
pub const BY_NUMBER: Index<SpaceRow> = Index {
    name: "by_number",
    key: |space| (space.number).map(|number| Key::new(number.get().to_string())),
};

/// The spaces of each repository.
pub const BY_REPOSITORY: Index<SpaceRow> = Index {
    name: "by_repository",
    key: |space| (space.repository_id.as_ref()).map(|id| Key::new(id.as_str())),
};

/// A space as its record keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceRow {
    pub id: SpaceId,
    /// None for a chat without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<RepositoryId>,
    /// None for a built-in space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<SpaceNumber>,
    /// Each key its agents' `--permission` narrowing sets, with its value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub narrowing: BTreeMap<String, String>,
    /// Where a space without a repository started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_dir: Option<PathBuf>,
    /// The worktree its agent works in, whatever its access to it; none for
    /// a space that works in its repository's checkout or its `root_dir`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<WorktreeId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disposable: bool,
    /// The task the daemon runs for it, while it waits or runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<SpaceTask>,
    #[serde(flatten)]
    pub record: StoredSpace,
}

/// What a space's record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredSpace {
    #[serde(
        default,
        skip_serializing_if = "shoal_protocol::labels::Labels::is_empty"
    )]
    pub labels: shoal_protocol::labels::Labels,
    pub name: SpaceName,
    /// The mode its agents run in; none for a space without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    pub created_at: UnixTime,
    /// Whether lists leave it out, as the daemon records space 0 and a
    /// task's space.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Whether an agent started in it before it was restored here, as its
    /// package said. The journal records each start since.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_started: bool,
}

/// The record a query selected as `column`.
pub fn stored(row: &Row<'_>, column: &str) -> rusqlite::Result<StoredSpace> {
    Ok(row.get::<_, Json<SpaceRecord>>(column)?.into_inner())
}

/// The name of the space whose record a query selected as `column`.
pub fn name(row: &Row<'_>, column: &str) -> rusqlite::Result<SpaceName> {
    Ok(stored(row, column)?.name)
}

/// The name of the space whose record a query selected as `column`, none
/// where an outer join found no space.
pub fn name_if_any(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<SpaceName>> {
    let record = row.get::<_, Option<Json<SpaceRecord>>>(column)?;
    Ok(record.map(|record| record.into_inner().name))
}

/// The record of the space `id`; none for no space.
pub fn of(state: &crate::State, id: &SpaceId) -> Option<StoredSpace> {
    Some(crate::spaces::space(state, id)?.record.clone())
}

/// The name of the space `id`; none for no space.
pub fn name_of(state: &crate::State, id: &SpaceId) -> Option<SpaceName> {
    Some(crate::spaces::space(state, id)?.record.name.clone())
}

/// The number of the space `id`; none for no space.
pub fn number_of(state: &crate::State, id: &SpaceId) -> Option<SpaceNumber> {
    crate::spaces::number(state, id)
}

#[cfg(test)]
mod tests;
