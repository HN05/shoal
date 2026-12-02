//! The row of each repository's runner registration.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge::ci::runner::RegisteredRunner;
use shoal_forge_types::numbers::RunnerId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::Write;
use shoal_store::records::Json;

use super::Registration;

shoal_store::stored_record! {
    /// A repository's runner registration, beside the repository's ID.
    RegistrationRecord(StoredRegistration) in runners.record;
    schema = crate::SCHEMA;
    samples = tests::registrations();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredRegistration {
    forge_repository: String,
    /// The repository's runner, on a forge that keeps one.
    runner: Option<StoredRunner>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredRunner {
    id: RunnerId,
    uuid: String,
    token: String,
}

impl From<&Registration> for StoredRegistration {
    fn from(registration: &Registration) -> Self {
        Self {
            forge_repository: registration.forge_repository.clone(),
            runner: (registration.runner.as_ref()).map(|runner| StoredRunner {
                id: runner.id,
                uuid: runner.uuid.clone(),
                token: runner.token.clone(),
            }),
        }
    }
}

impl From<StoredRegistration> for Registration {
    fn from(stored: StoredRegistration) -> Self {
        Self {
            forge_repository: stored.forge_repository,
            runner: (stored.runner).map(|runner| RegisteredRunner {
                id: runner.id,
                uuid: runner.uuid,
                token: runner.token,
            }),
        }
    }
}

/// Keep `registration` as the runner of the repository `id`.
pub fn keep(tx: &Write<'_>, id: &RepositoryId, registration: &Registration) -> Result<()> {
    let record = Json::<RegistrationRecord>::new(registration.into());
    tx.execute(
        "INSERT INTO runners(repository_id,record) VALUES (?1,?2)",
        params![id, record],
    )?;
    Ok(())
}

pub fn registration(db: &Connection, id: &RepositoryId) -> Result<Option<Registration>> {
    let record = db
        .query_row(
            "SELECT record FROM runners WHERE repository_id=?1",
            [id],
            |row| row.get::<_, Json<RegistrationRecord>>(0),
        )
        .optional()?;
    Ok(record.map(|record| record.into_inner().into()))
}

pub fn forget(tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
    tx.execute("DELETE FROM runners WHERE repository_id=?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests;
