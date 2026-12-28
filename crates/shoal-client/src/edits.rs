use std::path::PathBuf;

use anyhow::Result;
use shoal_protocol::{
    edits::{CheckedWrites, Edit, EditDiff, EditNumber, RecordedToolEdit, ToolEdit},
    protocol::{EditFilter, EditMethod},
    space_names::SpaceSelector,
    threads::ThreadNumber,
};

use crate::connection::{Daemon, pages, request};

/// Record what a tool call of the caller's agent changed, as its hook
/// reports it; what the agent is told about it.
pub async fn record(daemon: &impl Daemon, edit: ToolEdit) -> Result<RecordedToolEdit> {
    request(daemon, EditMethod::RecordEdit { edit }).await
}

pub async fn check_writes(daemon: &impl Daemon, paths: Vec<PathBuf>) -> Result<CheckedWrites> {
    request(daemon, EditMethod::CheckWrites { paths }).await
}

pub async fn list(daemon: &impl Daemon, filter: EditFilter) -> Result<Vec<Edit>> {
    pages(daemon, EditMethod::ListEdits { filter }).await
}

pub async fn diffs(daemon: &impl Daemon, filter: EditFilter) -> Result<Vec<EditDiff>> {
    pages(daemon, EditMethod::EditDiffs { filter }).await
}

/// Say the edits `edits`, bare numbers of `space` or else the caller's
/// own, are its agent's, and with `thread` for that thread.
pub async fn claim(
    daemon: &impl Daemon,
    space: Option<SpaceSelector>,
    edits: Vec<EditNumber>,
    thread: Option<ThreadNumber>,
) -> Result<Vec<Edit>> {
    let method = EditMethod::ClaimEdits {
        space,
        edits,
        thread,
    };
    request(daemon, method).await
}

pub async fn unclaim(
    daemon: &impl Daemon,
    space: Option<SpaceSelector>,
    edits: Vec<EditNumber>,
) -> Result<Vec<Edit>> {
    request(daemon, EditMethod::UnclaimEdits { space, edits }).await
}

/// Tell Shoal the user edited or saved the files `paths`, by absolute
/// path, as an editor sees them, so an edit an agent's command made to
/// one while it ran counts as mixed.
pub async fn report_edits(daemon: &impl Daemon, paths: Vec<std::path::PathBuf>) -> Result<()> {
    request(daemon, EditMethod::ReportEdits { paths }).await
}
