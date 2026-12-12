//! The resource lease records: each pool's recorded definition, and the
//! leases, with the checkout a repository lease borrows.
use std::collections::BTreeMap;

use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::resources::{RepositoryView, ResourceConfig};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State, Write};

use shoal_protocol::acquirers::Acquirer;
pub use shoal_protocol::resources::{Definition, LockMode, ResourceKind, ResourceLease, Scope};
use shoal_protocol::time::UnixTime;

shoal_store::stored_record! {
    /// The definition of a pool when its leases were granted.
    pub(crate) PoolKind(StoredPool) kind resource_pools {
        const INDEXES: &'static [Index<StoredPool>] = &[POOLS_BY_SCOPE];

        fn key(pool: &StoredPool) -> Key {
            pool_key(&pool.scope, &pool.name)
        }
    }
    schema = crate::SCHEMA;
    writer = PoolWriter;
    samples = tests::pools();
}

shoal_store::stored_record! {
    /// A resource lease a space holds, which goes with the space.
    pub(crate) LeaseKind(StoredLease) kind resource_leases {
        const REFERENCES: &'static [Reference<StoredLease>] = &[
            Reference::kind::<shoal_store::space_records::SpaceKind>("space",
                |lease| Some(Key::new(lease.workspace_id.as_str())),
                OnRemove::Cascade,
            ),
            Reference::kind::<PoolKind>(
                "pool",
                |lease| Some(pool_key(&lease.scope, &lease.pool)),
                OnRemove::Refuse,
            ),
            Reference::kind::<RepositoryKind>(
                "repository",
                |lease| (lease.repository.as_ref()).map(|checkout| Key::new(checkout.id.as_str())),
                OnRemove::Refuse,
            ),
        ];
        const UNIQUE: &'static [Index<StoredLease>] = &[BY_NAME];
        const INDEXES: &'static [Index<StoredLease>] = &[BY_WORKSPACE, BY_POOL, BY_REPOSITORY];

        fn key(lease: &StoredLease) -> Key {
            Key::new(&lease.id)
        }

        fn space(lease: &StoredLease) -> Option<SpaceId> {
            Some(lease.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = LeaseWriter;
    samples = tests::leases();
}

/// The pools of each scope.
const POOLS_BY_SCOPE: Index<StoredPool> = Index {
    name: "by_scope",
    key: |pool| Some(Key::new(pool.scope.to_string())),
};

/// The lease of each name a workspace holds in a pool, of which there is
/// one at most.
const BY_NAME: Index<StoredLease> = Index {
    name: "by_name",
    key: |lease| {
        let parts = [lease.workspace_id.as_str(), &lease.pool, &lease.name];
        Some(Key::of(&parts))
    },
};

/// The leases of each workspace.
const BY_WORKSPACE: Index<StoredLease> = Index {
    name: "by_workspace",
    key: |lease| Some(Key::new(lease.workspace_id.as_str())),
};

/// The leases of each pool.
const BY_POOL: Index<StoredLease> = Index {
    name: "by_pool",
    key: |lease| Some(pool_key(&lease.scope, &lease.pool)),
};

/// The leases that borrow each repository's checkout.
const BY_REPOSITORY: Index<StoredLease> = Index {
    name: "by_repository",
    key: |lease| (lease.repository.as_ref()).map(|checkout| Key::new(checkout.id.as_str())),
};

fn pool_key(scope: &Scope, pool: &str) -> Key {
    Key::of(&[&scope.to_string(), pool])
}

/// A pool's record: its scope and name, and its [`Definition`].
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredPool {
    scope: Scope,
    name: String,
    capacity: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    resources: BTreeMap<String, ResourceConfig>,
}

impl StoredPool {
    fn of(scope: &Scope, name: &str, definition: &Definition) -> Self {
        let Definition {
            capacity,
            reason,
            resources,
        } = definition.clone();
        Self {
            scope: scope.clone(),
            name: name.to_owned(),
            capacity,
            reason,
            resources,
        }
    }

    fn definition(&self) -> Definition {
        Definition {
            capacity: self.capacity,
            reason: self.reason.clone(),
            resources: self.resources.clone(),
        }
    }
}

/// A lease's record: what a [`ResourceLease`] holds, its checkout's path as
/// text.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredLease {
    id: String,
    workspace_id: SpaceId,
    scope: Scope,
    pool: String,
    name: String,
    mode: LockMode,
    acquirer: Acquirer,
    /// The pool member it was granted.
    resource: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    created_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repository: Option<StoredCheckout>,
}

/// The repository whose checkout a lease borrows, and where it is.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredCheckout {
    id: RepositoryId,
    path: String,
}

impl StoredLease {
    fn of(lease: &ResourceLease) -> Result<Self> {
        let ResourceLease {
            repository,
            mode,
            id,
            workspace_id,
            scope,
            pool,
            name,
            resource,
            reason,
            created_at,
            acquirer,
        } = lease.clone();
        let repository = repository
            .map(|RepositoryView { id, path }| {
                let path = path.to_str().context("repository path is not UTF-8")?;
                anyhow::Ok(StoredCheckout {
                    id,
                    path: path.to_owned(),
                })
            })
            .transpose()?;
        Ok(Self {
            id,
            workspace_id,
            scope,
            pool,
            name,
            mode,
            acquirer,
            resource,
            reason,
            created_at,
            repository,
        })
    }

    fn lease(&self) -> ResourceLease {
        ResourceLease {
            repository: (self.repository.as_ref()).map(|checkout| RepositoryView {
                id: checkout.id.clone(),
                path: checkout.path.clone().into(),
            }),
            mode: self.mode,
            id: self.id.clone(),
            workspace_id: self.workspace_id.clone(),
            scope: self.scope.clone(),
            pool: self.pool.clone(),
            name: self.name.clone(),
            resource: self.resource.clone(),
            reason: self.reason.clone(),
            created_at: self.created_at,
            acquirer: self.acquirer.clone(),
        }
    }
}

/// Operations on the client type [`ResourceLease`] that only the `shoal` command uses.
pub(super) trait ResourceLeaseExt {
    /// Leases record the member's kind through their mode and repository binding.
    fn kind(&self) -> ResourceKind;
}

impl ResourceLeaseExt for ResourceLease {
    fn kind(&self) -> ResourceKind {
        match (&self.repository, self.mode) {
            (Some(_), _) => ResourceKind::Repo,
            (None, LockMode::Permit) => ResourceKind::Semaphore,
            (None, LockMode::Read | LockMode::Write) => ResourceKind::Rwlock,
        }
    }
}

/// `leases` in the order of their scope, pool, member, name and ID.
fn in_order<'a>(leases: impl Iterator<Item = &'a StoredLease>) -> Vec<ResourceLease> {
    let mut leases: Vec<ResourceLease> = leases.map(StoredLease::lease).collect();
    leases.sort_by(|a, b| {
        let key = |lease: &ResourceLease| {
            let ResourceLease {
                scope,
                pool,
                resource,
                name,
                id,
                ..
            } = lease;
            (
                scope.to_string(),
                pool.clone(),
                resource.clone(),
                name.clone(),
                id.clone(),
            )
        };
        key(a).cmp(&key(b))
    });
    leases
}

/// The leases `owner` holds, or every workspace's for none.
pub fn leases(state: &State, owner: Option<&SpaceId>) -> Vec<ResourceLease> {
    match owner {
        Some(owner) => in_order(state.find::<LeaseKind>(&BY_WORKSPACE, &Key::new(owner.as_str()))),
        None => in_order(state.all::<LeaseKind>()),
    }
}

/// The workspaces that hold a lease of the pool or resource `name`.
pub fn holding_workspaces(state: &State, name: &str) -> Vec<SpaceId> {
    let mut holding: Vec<SpaceId> = (state.all::<LeaseKind>())
        .filter(|lease| lease.pool == name || lease.resource == name)
        .map(|lease| lease.workspace_id.clone())
        .collect();
    holding.sort();
    holding.dedup();
    holding
}

/// The workspaces that hold a lease of the pool `pool` of `scope`.
pub fn pool_holders(state: &State, scope: &Scope, pool: &str) -> Vec<SpaceId> {
    let mut holding: Vec<SpaceId> = (state.find::<LeaseKind>(&BY_POOL, &pool_key(scope, pool)))
        .map(|lease| lease.workspace_id.clone())
        .collect();
    holding.sort();
    holding.dedup();
    holding
}

/// The workspaces whose leases borrow the checkout of `repository`.
pub(super) fn borrowers(state: &State, repository: &RepositoryId) -> Vec<SpaceId> {
    let key = Key::new(repository.as_str());
    let mut holding: Vec<SpaceId> = (state.find::<LeaseKind>(&BY_REPOSITORY, &key))
        .map(|lease| lease.workspace_id.clone())
        .collect();
    holding.sort();
    holding.dedup();
    holding
}

/// The lease `name` of `pool` that `workspace` holds.
// Deliberately independent of scope: configuration drift must not hide a name
// already held by this workspace under the previous scope.
pub(super) fn named_lease(
    state: &State,
    workspace: &SpaceId,
    pool: &str,
    name: &str,
) -> Option<ResourceLease> {
    let key = Key::of(&[workspace.as_str(), pool, name]);
    (state.find::<LeaseKind>(&BY_NAME, &key).next()).map(StoredLease::lease)
}

pub(super) fn pool_leases(state: &State, scope: &Scope, pool: &str) -> Vec<ResourceLease> {
    in_order(state.find::<LeaseKind>(&BY_POOL, &pool_key(scope, pool)))
}

/// The definition recorded when a pool's leases were granted, if any.
pub(super) fn stored_definition(state: &State, scope: &Scope, pool: &str) -> Option<Definition> {
    (state.get::<PoolKind>(&pool_key(scope, pool))).map(StoredPool::definition)
}

pub(super) fn save_definition(tx: &Write<'_>, scope: &Scope, pool: &str, definition: &Definition) {
    tx.put(&PoolWriter::new(), StoredPool::of(scope, pool, definition));
}

/// Forget the definitions recorded for the pools a repository's config
/// defines, as its removal does.
pub fn forget_repository_pools(tx: &Write<'_>, repository: &RepositoryId) {
    let scope = Key::new(Scope::Repo(repository.clone()).to_string());
    let state = tx.state();
    for pool in state.find::<PoolKind>(&POOLS_BY_SCOPE, &scope) {
        tx.remove(&PoolWriter::new(), &pool_key(&pool.scope, &pool.name));
    }
}

/// Record `lease`, or replace the one of its ID.
pub(super) fn put_lease(tx: &Write<'_>, lease: &ResourceLease) -> Result<()> {
    tx.put(&LeaseWriter::new(), StoredLease::of(lease)?);
    Ok(())
}

/// Forget every lease `workspace` holds.
pub(crate) fn forget_leases(tx: &Write<'_>, workspace: &SpaceId) {
    let keys: Vec<Key> = (tx
        .state()
        .find::<LeaseKind>(&BY_WORKSPACE, &Key::new(workspace.as_str())))
    .map(|lease| Key::new(&lease.id))
    .collect();
    for key in &keys {
        tx.remove(&LeaseWriter::new(), key);
    }
}

/// Forget the lease `name` of `pool` that `workspace` holds; whether it
/// held one.
pub(super) fn remove_lease(tx: &Write<'_>, workspace: &SpaceId, pool: &str, name: &str) -> bool {
    match named_lease(&tx.state(), workspace, pool, name) {
        Some(lease) => tx.remove(&LeaseWriter::new(), &Key::new(lease.id)),
        None => false,
    }
}

#[cfg(test)]
mod tests;
