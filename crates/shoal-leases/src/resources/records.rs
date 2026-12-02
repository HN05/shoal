//! The resource lease records: reading, inserting and naming leases, and each
//! pool's recorded definition.
use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::resources::ResourceConfig;
use shoal_store::Write;
use shoal_store::records::Json;

use shoal_protocol::acquirers::Acquirer;
pub use shoal_protocol::resources::{Definition, LockMode, ResourceKind, ResourceLease, Scope};
use shoal_protocol::time::UnixTime;

shoal_store::stored_record! {
    /// The definition of a pool when its leases were granted, as its row
    /// keeps it beside the pool's scope and name.
    DefinitionRecord(StoredDefinition) in resource_pools.definition;
    samples = tests::definitions();
}

shoal_store::stored_record! {
    /// What a lease's row keeps beside the columns a constraint names.
    pub(super) LeaseRecord(StoredLease) in resource_leases.record;
    samples = tests::leases();
}

/// The member a lease was granted, why it was acquired and when.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredLease {
    resource: String,
    reason: Option<String>,
    created_at: UnixTime,
}

/// The record of `lease`.
pub(super) fn lease_record(lease: &ResourceLease) -> Json<LeaseRecord> {
    Json::new(StoredLease {
        resource: lease.resource.clone(),
        reason: lease.reason.clone(),
        created_at: lease.created_at,
    })
}

/// What a pool's row keeps as JSON of its [`Definition`].
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct StoredDefinition {
    capacity: u32,
    reason: Option<String>,
    resources: BTreeMap<String, ResourceConfig>,
}

impl StoredDefinition {
    fn of(definition: &Definition) -> Self {
        let Definition {
            capacity,
            reason,
            resources,
        } = definition.clone();
        Self {
            capacity,
            reason,
            resources,
        }
    }

    fn definition(self) -> Definition {
        let Self {
            capacity,
            reason,
            resources,
        } = self;
        Definition {
            capacity,
            reason,
            resources,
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

pub(super) const LEASE_COLUMNS: &str = "id,workspace_id,scope,pool,name,mode,acquirer,acquirer_id,
    record,
    (SELECT repository_id FROM repository_resource_leases WHERE lease_id=resource_leases.id) AS repository_id,
    (SELECT record FROM repository_resource_leases WHERE lease_id=resource_leases.id) AS repository_record";

pub(super) fn row_lease(row: &rusqlite::Row<'_>) -> rusqlite::Result<ResourceLease> {
    let stored = row.get::<_, Json<LeaseRecord>>("record")?.into_inner();
    Ok(ResourceLease {
        repository: super::repositories::row_view(row)?,
        id: row.get("id")?,
        workspace_id: row.get("workspace_id")?,
        scope: row.get("scope")?,
        pool: row.get("pool")?,
        name: row.get("name")?,
        resource: stored.resource,
        reason: stored.reason,
        created_at: stored.created_at,
        mode: row.get("mode")?,
        acquirer: row_acquirer(row)?,
    })
}

/// `leases` in the order of their scope, pool, member, name and ID.
fn in_order(mut leases: Vec<ResourceLease>) -> Vec<ResourceLease> {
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

/// The acquirer a lease row records in its two columns.
pub fn row_acquirer(row: &rusqlite::Row<'_>) -> rusqlite::Result<Acquirer> {
    let index = row.as_ref().column_index("acquirer")?;
    Acquirer::from_parts(row.get(index)?, row.get("acquirer_id")?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    })
}

pub(super) fn leases_query(by_owner: bool) -> String {
    let filter = if by_owner {
        "WHERE workspace_id=?1"
    } else {
        ""
    };
    format!("SELECT {LEASE_COLUMNS} FROM resource_leases {filter}")
}

pub fn leases(db: &Connection, owner: Option<&SpaceId>) -> Result<Vec<ResourceLease>> {
    let leases = db
        .prepare(&leases_query(owner.is_some()))?
        .query_map(rusqlite::params_from_iter(owner), row_lease)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(in_order(leases))
}

/// The workspaces that hold a lease of the pool or resource `name`.
pub fn holding_workspaces(db: &Connection, name: &str) -> Result<Vec<SpaceId>> {
    let mut holding: Vec<SpaceId> = (leases(db, None)?.into_iter())
        .filter(|lease| lease.pool == name || lease.resource == name)
        .map(|lease| lease.workspace_id)
        .collect();
    holding.sort();
    holding.dedup();
    Ok(holding)
}

// Deliberately independent of scope: configuration drift must not hide a name
// already held by this workspace under the previous scope.
pub(super) fn named_lease(
    db: &Connection,
    workspace: &SpaceId,
    pool: &str,
    name: &str,
) -> Result<Option<ResourceLease>> {
    Ok(db
        .query_row(
            &format!("SELECT {LEASE_COLUMNS} FROM resource_leases WHERE workspace_id=?1 AND pool=?2 AND name=?3"),
            params![workspace, pool, name],
            row_lease,
        )
        .optional()?)
}

pub(super) fn pool_leases(
    db: &Connection,
    scope: &Scope,
    pool: &str,
) -> Result<Vec<ResourceLease>> {
    let leases = db
        .prepare(&format!(
            "SELECT {LEASE_COLUMNS} FROM resource_leases WHERE scope=?1 AND pool=?2"
        ))?
        .query_map(params![scope, pool], row_lease)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(in_order(leases))
}

/// The definition recorded when a pool's leases were granted, if any.
pub(super) fn stored_definition(
    tx: &Connection,
    scope: &Scope,
    pool: &str,
) -> Result<Option<Definition>> {
    let stored = tx
        .query_row(
            "SELECT definition FROM resource_pools WHERE scope=?1 AND name=?2",
            params![scope, pool],
            |r| r.get::<_, Json<DefinitionRecord>>(0),
        )
        .optional()?;
    Ok(stored.map(|stored| stored.into_inner().definition()))
}

pub(super) fn save_definition(
    tx: &Write<'_>,
    scope: &Scope,
    pool: &str,
    definition: &Definition,
) -> Result<()> {
    tx.execute(
        "INSERT INTO resource_pools(scope,name,definition) VALUES (?1,?2,?3) ON CONFLICT(scope,name) DO UPDATE SET definition=excluded.definition",
        params![
            scope,
            pool,
            Json::<DefinitionRecord>::new(StoredDefinition::of(definition))
        ],
    )?;
    Ok(())
}

/// Forget the definitions recorded for the pools a repository's config
/// defines, as its removal does.
pub fn forget_repository_pools(tx: &Write<'_>, repository: &RepositoryId) -> Result<()> {
    tx.execute(
        "DELETE FROM resource_pools WHERE scope=?1",
        [Scope::Repo(repository.clone())],
    )?;
    Ok(())
}

pub(super) fn insert_lease(tx: &Write<'_>, lease: &ResourceLease) -> Result<()> {
    tx.execute(
        "INSERT INTO resource_leases(id,workspace_id,scope,pool,name,mode,acquirer,acquirer_id,record)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            lease.id,
            lease.workspace_id,
            lease.scope,
            lease.pool,
            lease.name,
            lease.mode,
            lease.acquirer.kind(),
            lease.acquirer.id(),
            lease_record(lease),
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
