//! How an alert's row keeps the records of its files another machine keeps,
//! which relayed it.
use rusqlite::Row;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::files::{KeptCopy, SentFile};
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// The records of an alert's files another machine keeps.
    pub RelayedFiles(Vec<StoredFile>) in alerts.relayed_files;
    samples = tests::files();
}

/// What an alert's row keeps of a [`SentFile`].
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredFile {
    id: i64,
    space: SpaceId,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(flatten)]
    copy: KeptCopy,
}

/// The column of `files`.
pub fn column(files: &[SentFile]) -> Json<RelayedFiles> {
    let stored = files.iter().cloned().map(|file| {
        let SentFile {
            id,
            space,
            name,
            title,
            copy,
        } = file;
        StoredFile {
            id,
            space,
            name,
            title,
            copy,
        }
    });
    Json::new(stored.collect())
}

/// The files the `relayed_files` column of `row` keeps.
pub fn read(row: &Row<'_>) -> rusqlite::Result<Vec<SentFile>> {
    let stored = row.get::<_, Json<RelayedFiles>>("relayed_files")?;
    let files = stored.into_inner().into_iter().map(|file| {
        let StoredFile {
            id,
            space,
            name,
            title,
            copy,
        } = file;
        SentFile {
            id,
            space,
            name,
            title,
            copy,
        }
    });
    Ok(files.collect())
}

#[cfg(test)]
mod tests;
