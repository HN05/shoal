//! What recording a space's changes diffs against and attributes by: the
//! snapshot base, the commands its agent runs and the edits an editor
//! reported.
use shoal_store::Write;
use shoal_store::records::Json;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// The snapshot a space's next change is diffed against.
    BaseRecord(StoredBase) in space_change_bases.record;
    schema = crate::SCHEMA;
    samples = vec![StoredBase { tree: "4b825dc642cb6eb9a060e54bf8d69288fbee4904".into() }];
}

/// What a space's snapshot base keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredBase {
    tree: String,
}

shoal_store::stored_record! {
    /// When a command an agent runs started.
    CommandRecord(StoredCommand) in space_change_commands.record;
    schema = crate::SCHEMA;
    samples = vec![StoredCommand { started_at: UnixTime::from_seconds(1_795_721_037) }];
}

/// What a running command's row keeps beside its call.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredCommand {
    started_at: UnixTime,
}

shoal_store::stored_record! {
    /// When an editor last reported the user edited a file.
    EditReportRecord(StoredEditReport) in space_edit_reports.record;
    schema = crate::SCHEMA;
    samples = vec![StoredEditReport { at: UnixTime::from_seconds(1_795_721_037) }];
}

/// What an editor report's row keeps beside its path.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredEditReport {
    at: UnixTime,
}

/// The snapshot the space `space`'s next change is diffed against.
pub(super) fn base(db: &Connection, space: &SpaceId) -> Result<Option<String>> {
    let base = db
        .query_row(
            "SELECT record FROM space_change_bases WHERE space_id=?1",
            [space],
            |row| row.get::<_, Json<BaseRecord>>(0),
        )
        .optional()?;
    Ok(base.map(|base| base.into_inner().tree))
}

pub fn set_base(tx: &Write<'_>, space: &SpaceId, tree: &str) -> Result<()> {
    let base = StoredBase {
        tree: tree.to_owned(),
    };
    tx.execute(
        "INSERT OR REPLACE INTO space_change_bases(space_id,record) VALUES (?1,?2)",
        params![space, Json::<BaseRecord>::new(base)],
    )?;
    Ok(())
}

/// When each command of the space `space`'s agent that runs now started.
pub(super) fn commands(db: &Connection, space: &SpaceId) -> Result<Vec<(String, UnixTime)>> {
    Ok(db
        .prepare("SELECT call,record FROM space_change_commands WHERE space_id=?1")?
        .query_map([space], |row| {
            let StoredCommand { started_at } = row.get::<_, Json<CommandRecord>>(1)?.into_inner();
            Ok((row.get(0)?, started_at))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn start_command(
    tx: &Write<'_>,
    space: &SpaceId,
    call: &str,
    at: UnixTime,
) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO space_change_commands(space_id,call,record) VALUES (?1,?2,?3)",
        params![
            space,
            call,
            Json::<CommandRecord>::new(StoredCommand { started_at: at })
        ],
    )?;
    Ok(())
}

pub(super) fn end_command(tx: &Write<'_>, space: &SpaceId, call: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM space_change_commands WHERE space_id=?1 AND call=?2",
        params![space, call],
    )?;
    Ok(())
}

/// Forget the commands of the space `space` that still run once its
/// agent's turn ended, which no hook will report the end of.
pub fn end_commands(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM space_change_commands WHERE space_id=?1",
        [space],
    )?;
    Ok(())
}

/// The paths of the space `space` an editor reported the user edited at
/// `since` or later.
pub(super) fn edited_since(
    db: &Connection,
    space: &SpaceId,
    since: UnixTime,
) -> Result<Vec<String>> {
    let reports = db
        .prepare("SELECT path,record FROM space_edit_reports WHERE space_id=?1")?
        .query_map([space], |row| {
            let StoredEditReport { at } = row.get::<_, Json<EditReportRecord>>(1)?.into_inner();
            Ok((row.get(0)?, at))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(reported_since(reports, since))
}

/// The paths of `reports`, each with when it was last reported edited,
/// reported at `since` or later.
fn reported_since(reports: Vec<(String, UnixTime)>, since: UnixTime) -> Vec<String> {
    (reports.into_iter())
        .filter_map(|(path, at)| (at >= since).then_some(path))
        .collect()
}

/// Record that an editor reported the user edited the file `path` of the
/// space `space`'s worktree at `at`.
pub(super) fn report_edit(tx: &Write<'_>, space: &SpaceId, path: &str, at: UnixTime) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO space_edit_reports(space_id,path,record) VALUES (?1,?2,?3)",
        params![
            space,
            path,
            Json::<EditReportRecord>::new(StoredEditReport { at })
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
