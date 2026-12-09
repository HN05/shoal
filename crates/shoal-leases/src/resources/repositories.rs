//! Borrow registered checkouts without creating or deleting filesystem views.
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

use super::{Definition, RepositoryView, ResourceLease};
use crate::{
    daemon::{Daemon, Records, Unborrowable},
    model::Repository,
    repository,
};

/// Registered repositories named by a pool's members, keyed by selector.
pub(super) type Related = BTreeMap<String, Result<Repository>>;

/// Resolve selectors before the claim transaction: remote identity reads
/// each local checkout's origin. Failures surface only if their member is chosen.
pub(super) async fn related(daemon: &dyn Daemon, definition: &Definition) -> Result<Related> {
    let selectors: BTreeSet<_> = definition
        .resources
        .values()
        .filter_map(|resource| resource.repo.as_deref())
        .collect();
    if selectors.is_empty() {
        return Ok(Related::new());
    }
    let repositories = daemon.repositories().repositories().await?;
    let mut related = Related::new();
    for selector in selectors {
        let repo = repository::select(&repositories, selector, &shoal_core::git::origins())
            .await
            .cloned()
            .with_context(|| format!("resolve related repository {selector}"));
        related.insert(selector.to_owned(), repo);
    }
    Ok(related)
}

pub(super) fn resolve(
    db: &Connection,
    records: &dyn Records,
    selector: &str,
    related: &mut Related,
) -> Result<RepositoryView> {
    let repo = related
        .remove(selector)
        .with_context(|| format!("related repository was not resolved: {selector}"))??;
    let unborrowable = records.repositories().unborrowable(db, &repo)?;
    let refusal = |reason| match reason {
        Unborrowable::Registration => "registration changed",
        Unborrowable::Removal => "removal is incomplete",
        Unborrowable::Move => "move is incomplete",
        Unborrowable::Worktree => "checkout belongs to a managed workspace",
    };
    if let Some(reason) = unborrowable.filter(|reason| *reason != Unborrowable::Worktree) {
        bail!("related repository {}: {selector}", refusal(reason));
    }
    ensure!(
        fs::canonicalize(&repo.path)
            .with_context(|| format!("related repository checkout is unavailable: {selector}"))?
            == repo.path
            && repo.path.is_dir()
            && repo.path.join(".git").exists(),
        "related repository checkout is unavailable or moved: {selector}"
    );
    if let Some(reason) = unborrowable {
        bail!("related repository {}: {selector}", refusal(reason));
    }
    Ok(RepositoryView {
        id: repo.id,
        path: repo.path,
    })
}

shoal_store::stored_record! {
    /// Where the checkout a repository lease borrows is, beside the lease
    /// and the repository.
    CheckoutRecord(StoredCheckout) in repository_resource_leases.record;
    schema = crate::SCHEMA;
    samples = tests::checkouts();
}

/// The path of the checkout a repository lease borrows.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredCheckout {
    path: String,
}

pub(super) fn record(db: &Write<'_>, lease: &ResourceLease) -> Result<()> {
    if let Some(repo) = &lease.repository {
        let path = repo.path.to_str().context("repository path is not UTF-8")?;
        let checkout = Json::<CheckoutRecord>::new(StoredCheckout {
            path: path.to_owned(),
        });
        db.execute(
            "INSERT INTO repository_resource_leases(lease_id,repository_id,record) VALUES (?1,?2,?3)",
            params![lease.id, repo.id, checkout],
        )?;
    }
    Ok(())
}

/// The repository a lease row of [`super::records::LEASE_COLUMNS`] borrows,
/// none for a lease of another kind.
pub(super) fn row_view(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<RepositoryView>> {
    let Some(id) = row.get::<_, Option<RepositoryId>>("repository_id")? else {
        return Ok(None);
    };
    let checkout = row.get::<_, Json<CheckoutRecord>>("repository_record")?;
    Ok(Some(RepositoryView {
        id,
        path: checkout.into_inner().path.into(),
    }))
}

/// Check in the transaction that records removal, excluding its own workspaces
/// whose leases will be released by the shared workspace removal path.
pub fn ensure_no_external_leases(
    db: &Connection,
    records: &dyn Records,
    repository_id: &RepositoryId,
) -> Result<()> {
    ensure!(
        !borrowed(db, records, repository_id)?,
        "repository is borrowed by another workspace; release its repo resource leases first"
    );
    Ok(())
}

/// Whether a workspace of another repository holds a lease on one of the
/// repository's resources.
pub fn borrowed(
    db: &Connection,
    records: &dyn Records,
    repository_id: &RepositoryId,
) -> Result<bool> {
    let holders: Vec<SpaceId> = db
        .prepare(
            "SELECT DISTINCT l.workspace_id FROM repository_resource_leases r
             JOIN resource_leases l ON l.id=r.lease_id WHERE r.repository_id=?1",
        )?
        .query_map([repository_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for holder in holders {
        let repository = records.spaces().space_repository(db, &holder)?;
        if repository.is_some_and(|repository| repository != *repository_id) {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests;
