//! The events of attached files, built from the record a trigger saw.
use anyhow::{Context, Result};
use rusqlite::Connection;
use serde::Deserialize;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{FileEventDetails, FileEventKind};
use shoal_protocol::files::{AttachedFile, AttachedTo, Attacher, KeptCopy, SessionCopy};

use crate::space_files::{SpaceFileRow, StoredSpaceFile};

/// Record that the file `source`, a `space_files` row, was added or
/// removed as `kind` says.
pub(super) fn append(db: &Connection, kind: FileEventKind, source: &str) -> Result<()> {
    let file: FileRow =
        serde_json::from_str(source).with_context(|| format!("invalid file record {source}"))?;
    store(db, file.details(kind)?)
}

/// Record that `file` was added or removed as `kind` says, in the write
/// that puts or removes its record.
pub fn record(db: &crate::Write<'_>, kind: FileEventKind, file: &SpaceFileRow) -> Result<()> {
    let row = FileRow {
        id: file.id,
        space_id: file.space_id.clone(),
        repository_id: file.repository_id.clone(),
        path: file.path.clone(),
        attached_by: file.attached_by.clone().into(),
        session: file.session.clone().map(Into::into),
        record: file.record.clone(),
    };
    store(db, row.details(kind)?)
}

/// Store `details` as the journal's record of a file's event.
fn store(db: &Connection, details: FileEventDetails) -> Result<()> {
    let kind = details.kind;
    let record = super::JournalRecord::File(Box::new(details.clone()));
    let at = shoal_protocol::time::UnixTime::now();
    super::insert(db, at, Some(&details.space_id), kind.as_str(), &record)?;
    Ok(())
}

/// A `space_files` row, by its column names.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRow {
    id: i64,
    space_id: SpaceId,
    repository_id: Option<RepositoryId>,
    path: std::path::PathBuf,
    attached_by: Attacher,
    session: Option<SessionCopy>,
    record: StoredSpaceFile,
}

impl FileRow {
    fn details(self, kind: FileEventKind) -> Result<FileEventDetails> {
        let StoredSpaceFile {
            space,
            source,
            name,
            title,
            bytes,
            created_at,
        } = self.record;
        let space = AttachedTo {
            id: self.space_id.clone(),
            name: space,
        };
        Ok(FileEventDetails {
            kind,
            space_id: self.space_id,
            repository_id: self.repository_id,
            file: AttachedFile {
                id: self.id,
                space,
                source,
                name,
                title,
                copy: KeptCopy::Here { path: self.path },
                bytes,
                created_at,
                attached_by: self.attached_by,
                session: self.session,
                expires_at: None,
            },
        })
    }
}
