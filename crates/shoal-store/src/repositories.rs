//! The registered repositories, which core keeps since other schemas'
//! records refer to them, and which `shoal-repositories` alone writes.
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use shoal_protocol::model::Repository;

use crate::kinds::{Index, Lifecycle};
use crate::{Key, State};
use RepositoryState::{Moving, Registered, Removing};
use shoal_protocol::subscriptions::changes::Affected;

crate::stored_record! {
    /// A registered repository.
    pub RepositoryKind(StoredRepository) kind repositories {
        const UNIQUE: &'static [Index<StoredRepository>] = &[BY_NUMBER, BY_PATH, BY_NAME];
        const LIFECYCLE: Option<Lifecycle<StoredRepository>> = Some(Lifecycle {
            field: "state",
            state: |repository| repository.state.as_str(),
            // A removal that deletes the repository ends with its record.
            moves: &[
                (Registered.as_str(), Moving.as_str()),
                (Moving.as_str(), Registered.as_str()),
                (Registered.as_str(), Removing.as_str()),
                (Removing.as_str(), Registered.as_str()),
            ],
        });

        fn key(repository: &StoredRepository) -> Key {
            Key::new(repository.id.as_str())
        }

        fn affects(state: &State, repository: &StoredRepository) -> Vec<Affected> {
            let key = Key::new(repository.id.as_str());
            let spaces = state.find::<crate::space_records::SpaceKind>(&crate::space_records::BY_REPOSITORY, &key);
            let spaces = spaces.map(|space| Affected::Space(space.id.clone()));
            [Affected::Repository(repository.id.clone())].into_iter().chain(spaces).collect()
        }
    }
    schema = crate::CORE;
    writer = pub RegisteredRepositoryWriter;
    samples = tests::repositories();
}

/// The repository each number selects.
const BY_NUMBER: Index<StoredRepository> = Index {
    name: "by_number",
    key: |repository| Some(Key::new(repository.number.get().to_string())),
};

/// The repository of each checkout.
pub const BY_PATH: Index<StoredRepository> = Index {
    name: "by_path",
    key: |repository| Some(path_key(&repository.path)),
};

/// The repository each explicit name selects.
const BY_NAME: Index<StoredRepository> = Index {
    name: "by_name",
    key: |repository| repository.name.as_deref().map(Key::new),
};

/// Where a registered repository stands: whether a move of its directory
/// or its removal is under way, which refuses new work in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RepositoryState {
    /// No move or removal of it is under way.
    Registered,
    /// Its directory moves, so nothing new may start in its checkout.
    Moving,
    /// Its removal began, so it takes no new work.
    Removing,
}

impl RepositoryState {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Registered => "registered",
            Self::Moving => "moving",
            Self::Removing => "removing",
        }
    }
}

/// A registered repository, as [`Repository`] describes it, and where it
/// stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StoredRepository {
    id: RepositoryId,
    number: RepositoryNumber,
    path: PathBuf,
    source: String,
    last_used: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    workspaces_dir: PathBuf,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    contribution: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shared_url: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    separate_settings: bool,
    state: RepositoryState,
}

impl StoredRepository {
    /// Whether it records what `other` does, but when either was last used.
    pub fn same_but_use(&self, other: &Self) -> bool {
        let unused = |repository: &Self| Self {
            last_used: 0,
            ..repository.clone()
        };
        unused(self) == unused(other)
    }

    /// The record of `repository`, which registering it makes.
    pub fn registered(repository: &Repository) -> Self {
        Self::describing(repository, RepositoryState::Registered)
    }

    /// This record describing `repository`, as a change to it leaves it,
    /// where it stands.
    pub fn updated(&self, repository: &Repository) -> Self {
        let mut updated = Self::describing(repository, self.state);
        if self.needs_config_split() {
            updated.separate_settings = false;
        }
        updated
    }

    /// This record standing at `state`.
    pub fn standing(&self, state: RepositoryState) -> Self {
        Self {
            state,
            ..self.clone()
        }
    }

    pub fn needs_config_split(&self) -> bool {
        self.shared_url.is_some() && !self.separate_settings
    }

    pub fn with_separate_settings(mut self) -> Self {
        self.separate_settings = true;
        self
    }

    pub fn state(&self) -> RepositoryState {
        self.state
    }

    fn describing(repository: &Repository, state: RepositoryState) -> Self {
        Self {
            id: repository.id.clone(),
            number: repository.number,
            path: repository.path.clone(),
            source: repository.source.clone(),
            last_used: repository.last_used,
            name: repository.name.clone(),
            workspaces_dir: repository.workspaces_dir.clone(),
            contribution: repository.contribution,
            shared_url: repository.shared_url.clone(),
            separate_settings: repository.shared_url.is_some(),
            state,
        }
    }
}

impl From<&StoredRepository> for Repository {
    fn from(stored: &StoredRepository) -> Self {
        Self {
            id: stored.id.clone(),
            number: stored.number,
            path: stored.path.clone(),
            source: stored.source.clone(),
            last_used: stored.last_used,
            name: stored.name.clone(),
            workspaces_dir: stored.workspaces_dir.clone(),
            contribution: stored.contribution,
            shared_url: stored.shared_url.clone(),
        }
    }
}

/// The key [`BY_PATH`] gives the checkout at `path`.
pub fn path_key(path: &Path) -> Key {
    Key::new(path.to_string_lossy())
}

/// Every registered repository, the most recently used first.
pub fn repositories(state: &State) -> Vec<Repository> {
    let mut repositories: Vec<Repository> = (state.all::<RepositoryKind>())
        .map(Repository::from)
        .collect();
    repositories.sort_by_key(|repository| std::cmp::Reverse(repository.last_used));
    repositories
}

/// The registered repository `id`.
pub fn repository(state: &State, id: &RepositoryId) -> Option<Repository> {
    (state.get::<RepositoryKind>(&Key::new(id.as_str()))).map(Repository::from)
}

/// Where the registered repository `id` stands, none when it is not
/// registered.
pub fn repository_state(state: &State, id: &RepositoryId) -> Option<RepositoryState> {
    (state.get::<RepositoryKind>(&Key::new(id.as_str()))).map(StoredRepository::state)
}

/// The smallest number no registered repository holds, which a repository
/// registered next takes until its hub numbers it.
pub fn free_repository_number(state: &State) -> RepositoryNumber {
    RepositoryNumber::smallest_free(
        (state.all::<RepositoryKind>()).map(|repository| repository.number),
    )
}

#[cfg(test)]
mod tests;
