//! The record of each attached file's row, which `shoal-spaces` writes and
//! the journal and the crates that list sent files read.
use std::path::PathBuf;

use rusqlite::Row;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::files::{FileSource, KeptCopy, SentFile};
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::time::UnixTime;

use crate::records::Json;

crate::stored_record! {
    /// What an attached file's row keeps beside its keys, home and path.
    pub SpaceFileRecord(StoredSpaceFile) in space_files.record;
    samples = tests::files();
}

/// What an attached file's record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredSpaceFile {
    /// The name of its space: the one it has, or the last it had.
    pub space: SpaceName,
    pub source: FileSource,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub bytes: u64,
    pub created_at: UnixTime,
}

/// What a query of `space_files` selects to read a sent file with
/// [`sent_file`].
pub const SENT_FILE_COLUMNS: &str = "id,space_id,path,record";

/// Reads the columns [`SENT_FILE_COLUMNS`] names.
pub fn sent_file(row: &Row<'_>) -> rusqlite::Result<SentFile> {
    let StoredSpaceFile { name, title, .. } =
        row.get::<_, Json<SpaceFileRecord>>("record")?.into_inner();
    Ok(SentFile {
        id: row.get("id")?,
        space: row.get("space_id")?,
        name,
        title,
        copy: KeptCopy::Here {
            path: PathBuf::from(row.get::<_, String>("path")?),
        },
    })
}

#[cfg(test)]
mod tests;
