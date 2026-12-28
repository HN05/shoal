//! Each row holds what its record gives and else the least the schema
//! accepts, so that no test writes the columns of another subsystem's table
//! itself.
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, Row};
use shoal_ids::{
    execution_ids::ExecutionId,
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
    worktree_ids::WorktreeNumber,
};
use shoal_protocol::{
    events::EventDetails,
    model::{Base, Checkout, Execution, Head, Repository, Space, StartingCommit, Workspace},
    state::ExecutionState,
    test_support,
};
use shoal_refs::CommitId;

use crate::MadeForRecord;
use crate::executions::{ExecutionWriter, RecordedExecution};
use crate::records::Json;
use crate::repositories::{RegisteredRepositoryWriter, StoredRepository};
use crate::space_records::{SpaceRow, SpaceWriter};
use crate::workspace_records::{StoredCheckout, StoredHead, WorkspaceRow, WorkspaceWriter};
use crate::{Key, Write};

/// Skips a repository whose ID is recorded. The smallest number free
/// replaces the record's number.
pub fn repository(tx: &Write<'_>, repository: &Repository) -> Result<()> {
    let state = tx.state();
    if crate::repository(&state, &repository.id).is_some() {
        return Ok(());
    }
    let mut repository = repository.clone();
    repository.number = crate::free_repository_number(&state);
    tx.put(
        &RegisteredRepositoryWriter::new(),
        StoredRepository::registered(&repository),
    );
    Ok(())
}

/// Record `origin` as the registered repository `id`'s, as a read of its
/// checkout does.
pub fn repository_origin(tx: &Write<'_>, id: &RepositoryId, origin: Option<String>) -> Result<()> {
    let stored = tx
        .state()
        .get::<crate::repositories::RepositoryKind>(&Key::new(id.as_str()))
        .cloned();
    let stored = stored.context("the repository is registered")?;
    tx.put(
        &RegisteredRepositoryWriter::new(),
        stored.with_origin(origin),
    );
    Ok(())
}

pub fn repository_standing(
    tx: &Write<'_>,
    id: &RepositoryId,
    state: crate::repositories::RepositoryState,
) -> Result<()> {
    let stored = tx
        .state()
        .get::<crate::repositories::RepositoryKind>(&Key::new(id.as_str()))
        .cloned();
    let stored = stored.context("the repository is registered")?;
    tx.put(&RegisteredRepositoryWriter::new(), stored.standing(state));
    Ok(())
}

pub fn claim(tx: &Write<'_>, claim: crate::claims::StoredClaim) {
    tx.put(&crate::claims::ClaimsWriter::new(), claim);
}

pub fn release_claim(tx: &Write<'_>, id: crate::claims::ClaimId) {
    tx.remove(&crate::claims::ClaimsWriter::new(), &crate::claims::key(id));
}

pub fn agent_state(tx: &Write<'_>, id: &SpaceId, state: shoal_protocol::state::AgentState) {
    let reported = crate::agent_states::StoredAgentState {
        space_id: id.clone(),
        state,
        execution_id: None,
    };
    tx.put(&crate::agent_states::AgentStateWriter::new(), reported);
}

/// Git created its worktree and its setup has yet to finish. Returns the
/// number the store gives it in place of the record's.
pub fn workspace(db: &Write<'_>, workspace: &Workspace) -> Result<SpaceNumber> {
    let Checkout::Created { base, git_dir } = &workspace.checkout else {
        bail!("a seeded workspace has its worktree");
    };
    let record = crate::workspace_records::StoredWorkspace {
        error: workspace.error.clone(),
        observed_branch: workspace.branch().cloned(),
        ..Default::default()
    };
    let row = WorkspaceRow {
        id: workspace.repository.worktree.id.clone(),
        repository_id: workspace.repository_id().clone(),
        path: workspace.path.clone(),
        worktree_number: crate::spaces::free_worktree_number(&db.state(), []),
        state: workspace.state,
        returns_to: None,
        head: StoredHead::from(workspace.head.clone()),
        checkout: StoredCheckout::Created {
            base: base.clone().into(),
            git_dir: git_dir.clone(),
        },
        base_worktree_id: None,
        setup_finished: false,
        setup_skipped: workspace.setup_skipped,
        builds_on: None,
        record,
    };
    db.put(&WorkspaceWriter::new(), row);
    worker(db, workspace)
}

pub fn worker(db: &Write<'_>, workspace: &Workspace) -> Result<SpaceNumber> {
    let number = space(db, workspace, None)?;
    accesses(workspace)?;
    Ok(number)
}

/// Records the repository unless it is recorded.
pub fn ready_workspace(
    tx: &Write<'_>,
    repository: &str,
    id: &str,
    branch: &str,
) -> Result<Workspace> {
    let checkout = Path::new("/").join(repository);
    self::repository(tx, &test_support::repository(repository, &checkout))?;
    let path = Path::new("/work").join(id);
    let mut recorded = test_support::workspace(id, repository, branch, &path);
    recorded.number = workspace(tx, &recorded)?;
    let worktree = recorded.repository.worktree.id.clone();
    recorded.identify_worktree(worktree, worktree_number(tx, &recorded)?);
    Ok(recorded)
}

/// A seed numbers it as the smallest free.
pub fn worktree_number(db: &Write<'_>, workspace: &Workspace) -> Result<WorktreeNumber> {
    let row = crate::spaces::workspace_row(&db.state(), &workspace.id).cloned();
    Ok(row.context("the workspace is recorded")?.worktree_number)
}

/// Returns the number the store gives it in place of the record's.
pub fn chat(db: &Write<'_>, chat: &Space) -> Result<SpaceNumber> {
    let number = space(db, chat, chat.workdir.root_dir())?;
    accesses(chat)?;
    Ok(number)
}

pub fn bare_space(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    let row = SpaceRow {
        id: id.clone(),
        repository_id: None,
        number: Some(crate::spaces::free_number(&db.state())),
        narrowing: Default::default(),
        root_dir: None,
        worktree: None,
        disposable: false,
        task: None,
        record: space_record(id.as_str()).into_inner(),
    };
    put_space(db, row);
    crate::journal::created(db, id)
}

pub fn space_record(name: &str) -> Json<crate::space_records::SpaceRecord> {
    Json::new(crate::space_records::StoredSpace {
        labels: Default::default(),
        name: name.to_owned().into(),
        mode: None,
        created_at: shoal_protocol::time::UnixTime::from_seconds(0),
        hidden: false,
        agent_started: false,
        previous_directory: None,
    })
}

/// shoal-spaces records accesses to worktrees as its own records: a test
/// records them through it.
fn accesses<P: shoal_protocol::model::RepositoryPart>(space: &Space<P>) -> Result<()> {
    ensure!(
        space.accesses.is_empty(),
        "a seed records no accesses; record them through shoal-spaces"
    );
    Ok(())
}

fn space<P: shoal_protocol::model::RepositoryPart>(
    db: &Write<'_>,
    space: &Space<P>,
    root_dir: Option<&Path>,
) -> Result<SpaceNumber> {
    let number = crate::spaces::free_number(&db.state());
    let row = SpaceRow {
        id: space.id.clone(),
        repository_id: space.repository.repository_id().cloned(),
        number: Some(number),
        narrowing: crate::narrowings::narrowing_keys(&space.narrowing),
        root_dir: root_dir.map(Path::to_path_buf),
        worktree: space.worktree().map(|worktree| worktree.id.clone()),
        disposable: space.disposable,
        task: None,
        record: crate::space_records::StoredSpace {
            labels: space.labels.clone(),
            name: space.name.clone(),
            mode: space.mode.clone(),
            created_at: shoal_protocol::time::UnixTime::from_seconds(0),
            hidden: space.hidden,
            agent_started: false,
            previous_directory: None,
        },
    };
    put_space(db, row);
    crate::journal::created(db, &space.id)?;
    Ok(number)
}

/// Replaces its earlier record, or else goes after the executions recorded
/// before it.
pub fn execution(tx: &Write<'_>, execution: &Execution) -> Result<()> {
    record_execution(tx, execution, false)
}

pub fn shoal_run(tx: &Write<'_>, execution: &Execution) -> Result<()> {
    record_execution(tx, execution, true)
}

fn record_execution(tx: &Write<'_>, execution: &Execution, shoal_run: bool) -> Result<()> {
    let writer = ExecutionWriter::new();
    let earlier = crate::executions::get(&tx.state(), &execution.id).map(|earlier| earlier.number);
    let number = earlier.unwrap_or_else(|| crate::kind_ids::next(tx, &writer));
    let mut recorded = RecordedExecution::of(execution, number);
    recorded.details.shoal_run = shoal_run;
    // It runs in the worktree its space works in, as registration records.
    recorded.details.worktree_id = crate::spaces::worktree_of(&tx.state(), &execution.space_id);
    tx.put(&writer, recorded);
    Ok(())
}

pub fn ended_execution(tx: &Write<'_>, id: &ExecutionId) -> Result<()> {
    tx.remove(&ExecutionWriter::new(), &crate::Key::new(id.as_str()));
    Ok(())
}

pub fn ended_space_executions(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    let state = tx.state();
    for execution in crate::executions::of_space(&state, space) {
        ended_execution(tx, &execution.id)?;
    }
    Ok(())
}

/// Registers nothing of its processes or agent.
pub fn bare_execution(
    tx: &Write<'_>,
    id: &str,
    space: &SpaceId,
    state: ExecutionState,
) -> Result<()> {
    let mut recorded = test_support::execution(id, space.as_str());
    recorded.state = state;
    execution(tx, &recorded)
}

/// The journal records it as a move when the space had another.
pub fn parent(db: &Write<'_>, child: &SpaceId, parent: &SpaceId) -> Result<()> {
    let before = crate::parent_records::parent_id(&db.state(), child)?;
    link(
        db,
        crate::parent_records::ParentLink {
            space_id: child.clone(),
            parent_id: parent.clone(),
            elsewhere: None,
        },
    );
    crate::journal::relinked(db, child, &before)
}

/// Journals nothing, for a test of what the journal makes of a link.
pub fn link(db: &Write<'_>, link: crate::parent_records::ParentLink) {
    db.put(&crate::parent_records::ParentWriter::new(), link);
}

#[cfg(test)]
pub(crate) fn remove_parent_link(db: &Write<'_>, child: &SpaceId) {
    let key = Key::new(child.as_str());
    db.remove(&crate::parent_records::ParentWriter::new(), &key);
}

fn put_space(db: &Write<'_>, row: SpaceRow) {
    if !row.id.is_root() && crate::parent_records::link(&db.state(), &row.id).is_none() {
        link(
            db,
            crate::parent_records::ParentLink::top_level(row.id.clone()),
        );
    }
    db.put(&SpaceWriter::new(), row);
}

/// As a proposed issue of a removed space does.
pub fn number_hold(db: &Write<'_>, request: &str, repository: &str, number: SpaceNumber) {
    let hold = crate::number_holds::NumberHold {
        request_id: request.to_owned(),
        repository_id: shoal_ids::repository_ids::RepositoryId::from(repository),
        number,
    };
    db.put(&crate::number_holds::NumberHoldWriter::new(), hold);
}

/// Attached with a thread's post. Returns its record's ID.
pub fn space_file(db: &Write<'_>, space: &SpaceId, name: &str, path: &Path) -> Result<i64> {
    let record = crate::space_files::StoredSpaceFile {
        space: space.as_str().to_owned().into(),
        source: shoal_protocol::files::FileSource::Thread,
        name: name.to_owned(),
        title: None,
        bytes: 0,
        created_at: shoal_protocol::time::UnixTime::from_seconds(1),
    };
    let writer = crate::space_files::SpaceFileWriter::new();
    let id = crate::kind_ids::next(db, &writer);
    let row = crate::space_files::SpaceFileRow {
        id,
        space_id: space.clone(),
        parent_id: SpaceId::root(),
        repository_id: None,
        root_dir: None,
        path: path.to_owned(),
        attached_by: crate::space_files::StoredAttacher::User,
        session: None,
        record,
    };
    db.put(&writer, row);
    Ok(id)
}

pub fn expire_removed_files(db: &Write<'_>) {
    let writer = crate::space_files::RemovedFilesWriter::new();
    let removed: Vec<_> = (db.state().all::<crate::space_files::RemovedFilesKind>())
        .cloned()
        .collect();
    for mut files in removed {
        files.expires_at = shoal_protocol::time::UnixTime::from_seconds(0);
        db.put(&writer, files);
    }
}

pub fn removed_files(db: &Write<'_>, id: &SpaceId, expires_at: shoal_protocol::time::UnixTime) {
    let files = crate::space_files::RemovedFiles {
        space_id: id.clone(),
        expires_at,
    };
    db.put(&crate::space_files::RemovedFilesWriter::new(), files);
}

pub fn forget_removed_files(db: &Write<'_>, id: &SpaceId) {
    let writer = crate::space_files::RemovedFilesWriter::new();
    db.remove(&writer, &Key::new(id.as_str()));
}

pub fn attached_file(db: &Write<'_>, file: crate::space_files::SpaceFileRow) {
    db.put(&crate::space_files::SpaceFileWriter::new(), file);
}

pub fn forget_file(db: &Write<'_>, id: i64) {
    let writer = crate::space_files::SpaceFileWriter::new();
    db.remove(&writer, &Key::new(id.to_string()));
}

/// Journals the event whether or not its space is still recorded. Returns its
/// sequence number.
pub fn space_event(db: &Connection, details: &EventDetails) -> Result<i64> {
    Ok(crate::journal::store_space_event(db, details)?.get())
}

pub fn space_event_at(
    db: &Connection,
    details: &EventDetails,
    at: shoal_protocol::time::UnixTime,
) -> Result<i64> {
    Ok(crate::journal::store_space_event_at(db, details, at)?.get())
}

#[cfg(test)]
mod tests;

/// With the part of a removal record core keeps, which expires in a minute.
pub fn removal_record(db: &Write<'_>, id: &SpaceId, repository: Option<&str>) {
    let writer = crate::removed_spaces::RemovedSpaceWriter::new();
    let removed = crate::removed_spaces::RemovedSpaceRow {
        space_id: id.clone(),
        sequence: crate::kind_ids::next(db, &writer),
        repository_id: repository.map(shoal_ids::repository_ids::RepositoryId::from),
        expires_at: shoal_protocol::time::UnixTime::now() + std::time::Duration::from_secs(60),
    };
    db.put(&writer, removed);
}

pub fn expire_removal_records(db: &Write<'_>) {
    let state = db.state();
    for removed in crate::removed_spaces::all(&state) {
        expire_removal_record(
            db,
            &removed.space_id,
            shoal_protocol::time::UnixTime::from_seconds(0),
        );
    }
}

pub fn expire_removal_record(db: &Write<'_>, id: &SpaceId, at: shoal_protocol::time::UnixTime) {
    let state = db.state();
    let Some(removed) = crate::removed_spaces::removed(&state, id) else {
        return;
    };
    let removed = crate::removed_spaces::RemovedSpaceRow {
        expires_at: at,
        ..removed.clone()
    };
    db.put(&crate::removed_spaces::RemovedSpaceWriter::new(), removed);
}

pub fn set_workspace_error(db: &Write<'_>, id: &SpaceId, error: Option<&str>) -> Result<()> {
    update_workspace(db, id, |row| row.record.error = error.map(str::to_owned))
}

/// As its expiry leaves the store.
pub fn forget_removal_record(db: &Write<'_>, id: &SpaceId) {
    let writer = crate::removed_spaces::RemovedSpaceWriter::new();
    db.remove(&writer, &Key::new(id.as_str()));
}

/// Leaves the spaces that worked there.
pub fn forget_worktree(db: &Write<'_>, id: &shoal_ids::worktree_ids::WorktreeId) {
    db.remove(&WorkspaceWriter::new(), &Key::new(id.as_str()));
}

/// As a removal that keeps no removal record leaves them.
pub fn forget_space(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    let worktree = crate::spaces::space(&db.state(), id).and_then(|space| space.worktree.clone());
    if let Some(worktree) = worktree {
        db.remove(&WorkspaceWriter::new(), &Key::new(worktree.as_str()));
    }
    db.remove(&SpaceWriter::new(), &Key::new(id.as_str()));
    Ok(())
}

pub fn stack(db: &Write<'_>, id: &SpaceId, base: &SpaceId) -> Result<()> {
    let base = crate::spaces::space(&db.state(), base).and_then(|base| base.worktree.clone());
    let base = base.context("the base has no worktree")?;
    update_workspace(db, id, |row| row.base_worktree_id = Some(base))
}

pub fn unstack(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    update_workspace(db, id, |row| row.base_worktree_id = None)
}

pub fn worktree_path(db: &Write<'_>, id: &SpaceId, path: &Path) -> Result<()> {
    update_workspace(db, id, |row| row.path = path.to_owned())
}

pub fn setup_finished(db: &Write<'_>, id: &SpaceId, finished: bool) -> Result<()> {
    update_workspace(db, id, |row| row.setup_finished = finished)
}

pub fn setup_skipped(db: &Write<'_>, id: &SpaceId, skipped: bool) -> Result<()> {
    update_workspace(db, id, |row| row.setup_skipped = skipped)
}

pub fn base_ref(db: &Write<'_>, id: &SpaceId, reference: &str) -> Result<()> {
    update_workspace(db, id, |row| {
        if let Some(base) = row.base_mut() {
            base.reference = Some(reference.to_owned());
        }
    })
}

fn update_workspace(
    db: &Write<'_>,
    id: &SpaceId,
    change: impl FnOnce(&mut WorkspaceRow),
) -> Result<()> {
    let row = crate::spaces::workspace_row(&db.state(), id).cloned();
    let mut row = row.with_context(|| format!("no workspace {id}"))?;
    change(&mut row);
    db.put(&WorkspaceWriter::new(), row);
    Ok(())
}

/// For a test that writes the rows in SQL, as an earlier version kept them.
pub fn rows_recorded(db: &Write<'_>) -> Result<()> {
    // Number the worktrees a test left unnumbered, as migration 462 does.
    db.execute(
        "UPDATE workspaces SET worktree_number=rowid+1000 WHERE worktree_number IS NULL",
        [],
    )?;
    let ids = db
        .prepare("SELECT id FROM spaces UNION SELECT id FROM workspaces")?
        .query_map([], |row| row.get::<_, SpaceId>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids.iter().filter(|id| !id.is_built_in()) {
        put_row_records(db, id)?;
    }
    Ok(())
}

/// As `shoal-spaces` does after each write of the rows until the records
/// alone keep the spaces.
pub(super) fn put_row_records(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    let (space, workspace) = row_records(db, id)?;
    let key = crate::Key::new(id.as_str());
    match space {
        Some(space) => put_space(db, space),
        None => _ = db.remove(&SpaceWriter::new(), &key),
    }
    match workspace {
        Some(workspace) => db.put(&WorkspaceWriter::new(), workspace),
        None => _ = db.remove(&WorkspaceWriter::new(), &key),
    }
    Ok(())
}

/// None for a row that is gone.
fn row_records(
    db: &Connection,
    id: &SpaceId,
) -> Result<(
    Option<crate::space_records::SpaceRow>,
    Option<crate::workspace_records::WorkspaceRow>,
)> {
    let space = db
        .query_row(
            "SELECT repository_id,number,narrowing,root_dir,disposable,task,record
                FROM spaces WHERE id=?1",
            [id],
            |row| {
                let narrowing: Option<Json<crate::narrowings::NarrowingRecord>> = row.get(2)?;
                Ok(crate::space_records::SpaceRow {
                    id: id.clone(),
                    repository_id: row.get(0)?,
                    number: row.get(1)?,
                    narrowing: narrowing.map(Json::into_inner).unwrap_or_default(),
                    root_dir: row.get::<_, Option<String>>(3)?.map(PathBuf::from),
                    worktree: None,
                    disposable: row.get(4)?,
                    task: row.get(5)?,
                    record: crate::space_records::stored(row, "record")?,
                })
            },
        )
        .optional()?;
    let repository = space.as_ref().and_then(|space| space.repository_id.clone());
    let worktree = shoal_ids::worktree_ids::WorktreeId::from(id.to_string());
    let workspace = db
        .query_row(
            "SELECT path,worktree_number,state,branch,start_commit,made_for,base_commit,
                base_ref,git_dir,base_workspace_id,pending_plan,setup_finished,
                setup_skipped,builds_on,record
                FROM workspaces WHERE id=?1",
            [id],
            |row| {
                let stored: Json<crate::workspace_records::WorkspaceRecord> = row.get("record")?;
                Ok(crate::workspace_records::WorkspaceRow {
                    id: worktree.clone(),
                    repository_id: repository.clone().ok_or(rusqlite::Error::InvalidQuery)?,
                    path: PathBuf::from(row.get::<_, String>("path")?),
                    worktree_number: row.get("worktree_number")?,
                    state: row.get("state")?,
                    returns_to: None,
                    head: head(row)?.into(),
                    checkout: checkout(row)?.into(),
                    base_worktree_id: row.get("base_workspace_id")?,
                    setup_finished: row.get("setup_finished")?,
                    setup_skipped: row.get("setup_skipped")?,
                    builds_on: row.get("builds_on")?,
                    record: stored.into_inner(),
                })
            },
        )
        .optional()?;
    let space = space.map(|space| crate::space_records::SpaceRow {
        worktree: workspace.as_ref().map(|_| worktree.clone()),
        ..space
    });
    Ok((space, workspace))
}

/// The row holds exactly one of them.
fn head(row: &Row<'_>) -> rusqlite::Result<Head> {
    let conversion = |error: Box<dyn std::error::Error + Send + Sync>| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, error)
    };
    let made_for = (row.get::<_, Option<Json<MadeForRecord>>>("made_for")?)
        .map(|made_for| made_for.into_inner().into());
    match (
        row.get("branch")?,
        row.get::<_, Option<String>>("start_commit")?,
    ) {
        (Some(branch), None) if made_for.is_none() => Ok(Head::Branch(branch)),
        (None, Some(commit)) => Ok(Head::Commit(StartingCommit {
            commit: commit.into(),
            made_for,
        })),
        _ => Err(conversion(
            "a workspace row holds exactly one of a branch and a starting commit".into(),
        )),
    }
}

/// Pending while it holds the plan of its creation, else created, which the
/// table refuses without a base and admin directory.
fn checkout(row: &Row<'_>) -> rusqlite::Result<Checkout> {
    let base = match row.get::<_, Option<CommitId>>("base_commit")? {
        Some(commit) => Some(Base {
            commit,
            reference: row.get("base_ref")?,
        }),
        None => None,
    };
    let git_dir = row.get::<_, Option<String>>("git_dir")?.map(PathBuf::from);
    match (row.get::<_, Option<String>>("pending_plan")?, base, git_dir) {
        (Some(_), base, git_dir) => Ok(Checkout::Pending { base, git_dir }),
        (None, Some(base), Some(git_dir)) => Ok(Checkout::Created { base, git_dir }),
        (None, ..) => Err(rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Null,
            "a created workspace's row holds its base and admin directory".into(),
        )),
    }
}

/// As item `number` of space 0.
pub fn thread_number(db: &Write<'_>, id: i64, number: u32) {
    let writer = crate::thread_numbers::ThreadNumberWriter::new();
    let thread = crate::thread_numbers::ThreadNumber {
        id,
        space_number: None,
        number,
    };
    db.put(&writer, thread);
}
