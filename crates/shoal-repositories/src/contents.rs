//! What Shoal records inside a registered repository.
use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::model::Execution;
use shoal_protocol::space_names::SpaceName;
use shoal_store as store;
use shoal_store::Read;

const REPOSITORY_SPACES_QUERY: &str = "SELECT 1 FROM spaces WHERE repository_id=?1";

pub fn repository_has_spaces(db: &Connection, repository_id: &RepositoryId) -> Result<bool> {
    store::exists(db, REPOSITORY_SPACES_QUERY, [repository_id])
}

/// The IDs of the repository's spaces, workspaces and chats, by name.
pub fn repository_spaces(db: &Connection, repository_id: &RepositoryId) -> Result<Vec<SpaceId>> {
    let spaces = db
        .prepare("SELECT id,record FROM spaces WHERE repository_id=?1")?
        .query_map([repository_id], |row| {
            Ok((
                shoal_store::space_records::name(row, "record")?,
                row.get("id")?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(by_name(spaces))
}

/// The IDs of `spaces`, each with its name, by name and then by ID.
fn by_name(mut spaces: Vec<(SpaceName, SpaceId)>) -> Vec<SpaceId> {
    spaces.sort();
    spaces.into_iter().map(|(_, id)| id).collect()
}

/// Whether any workspace of the repository has a tracked execution.
pub fn repository_has_executions(db: &Connection, repository_id: &RepositoryId) -> Result<bool> {
    store::exists(
        db,
        "SELECT 1 FROM executions e JOIN spaces s ON s.id=e.space_id
            JOIN workspaces w ON w.id=s.id WHERE s.repository_id=?1",
        [repository_id],
    )
}

/// The executions running in the workspaces of repository `repository_id`.
pub fn repository_executions(
    db: &Connection,
    repository_id: &RepositoryId,
) -> Result<Vec<Execution>> {
    Ok(db
        .prepare(&format!(
            "SELECT {} FROM executions
                WHERE space_id IN (SELECT id FROM spaces JOIN workspaces USING(id)
                    WHERE repository_id=?1)",
            store::EXECUTION_COLUMNS
        ))?
        .query_map([repository_id], store::execution)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// A recorded checkout or workspace that lies in `directory`.
pub fn checkout_within(db: &Read<'_>, directory: &Path) -> Result<Option<PathBuf>> {
    let workspaces = db
        .prepare("SELECT path FROM workspaces")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let checkouts = store::repositories(db.state())
        .into_iter()
        .map(|repo| repo.path);
    Ok((checkouts.chain(workspaces.into_iter().map(PathBuf::from)))
        .find(|path| path.starts_with(directory)))
}

#[cfg(test)]
mod tests;
