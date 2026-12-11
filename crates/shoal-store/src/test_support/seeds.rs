//! The rows of the shared tables a test records, each holding what its
//! record gives and else the least the schema accepts, so that no test
//! writes the columns of another subsystem's table itself.
use std::path::Path;

use anyhow::{Result, bail, ensure};
use rusqlite::{Connection, params};
use shoal_ids::{
    execution_ids::ExecutionId,
    space_ids::{SpaceId, SpaceNumber},
    worktree_ids::WorktreeNumber,
};
use shoal_protocol::{
    events::EventDetails,
    model::{Checkout, Execution, Head, Repository, Space, Workspace},
    state::ExecutionState,
    test_support,
};

use crate::Write;
use crate::executions::{ExecutionWriter, RecordedExecution};
use crate::records::Json;
use crate::repositories::{RegisteredRepositoryWriter, StoredRepository};
use crate::space_records::SpaceWriter;
use crate::workspace_records::WorkspaceWriter;
use crate::{made_for_column, narrowing_column};

/// Record `repository`, unless a repository of its ID is recorded, under
/// the smallest number free in place of the record's.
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

/// Record `claim` as a daemon run holds it, for a test of a record that
/// refers to it.
pub fn claim(tx: &Write<'_>, claim: crate::claims::StoredClaim) {
    tx.put(&crate::claims::ClaimsWriter::new(), claim);
}

/// Release the claim `id`, as its daemon run does, for a test of what its
/// release clears.
pub fn release_claim(tx: &Write<'_>, id: crate::claims::ClaimId) {
    tx.remove(&crate::claims::ClaimsWriter::new(), &crate::claims::key(id));
}

/// Record that the agent of the space `id`, which Shoal did not launch,
/// reports `state`.
pub fn agent_state(tx: &Write<'_>, id: &SpaceId, state: shoal_protocol::state::AgentState) {
    let reported = crate::agent_states::StoredAgentState {
        space_id: id.clone(),
        state,
        execution_id: None,
    };
    tx.put(&crate::agent_states::AgentStateWriter::new(), reported);
}

/// Record `workspace`, whose worktree Git created and whose setup has yet
/// to finish, and return the number the store gives it in place of the
/// record's.
pub fn workspace(db: &Write<'_>, workspace: &Workspace) -> Result<SpaceNumber> {
    let Checkout::Created { base, git_dir } = &workspace.checkout else {
        bail!("a seeded workspace has its worktree");
    };
    let (branch, start_commit, made_for) = match &workspace.head {
        Head::Branch(branch) => (Some(branch), None, None),
        Head::Commit(start) => (None, Some(&start.commit), start.made_for.as_ref()),
    };
    let record = crate::workspace_records::StoredWorkspace {
        error: workspace.error.clone(),
        observed_branch: branch.cloned(),
        ..Default::default()
    };
    in_savepoint(db, || {
        db.execute(
            "INSERT INTO workspaces(id,path,branch,start_commit,made_for,state,
            record,base_commit,base_ref,git_dir,setup_skipped,worktree_number)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                workspace.repository.worktree.id,
                workspace.path.to_str(),
                branch,
                start_commit,
                made_for_column(made_for),
                workspace.state,
                Json::<crate::workspace_records::WorkspaceRecord>::new(record),
                base.commit,
                base.reference,
                git_dir.to_str(),
                workspace.setup_skipped,
                crate::spaces::free_worktree_number(&db.state()),
            ],
        )?;
        let number = space(db, workspace, None)?;
        accesses(workspace)?;
        Ok(number)
    })
}

/// Record a ready workspace `id` on the branch `branch` at `/work/<id>`, of
/// the repository `repository` at `/<repository>`, which it records unless
/// it is recorded.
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
    recorded.identify_worktree(worktree_number(tx, &recorded)?);
    Ok(recorded)
}

/// The number the store gave the worktree of `workspace`, which a seed
/// numbers as the smallest free.
pub fn worktree_number(db: &Connection, workspace: &Workspace) -> Result<WorktreeNumber> {
    Ok(db.query_row(
        "SELECT worktree_number FROM workspaces WHERE id=?1",
        [&workspace.repository.worktree.id],
        |row| row.get(0),
    )?)
}

/// Record `chat` and return the number the store gives it in place of the
/// record's.
pub fn chat(db: &Write<'_>, chat: &Space) -> Result<SpaceNumber> {
    in_savepoint(db, || {
        let root_dir = chat.workdir.root_dir().and_then(Path::to_str);
        let number = space(db, chat, root_dir)?;
        accesses(chat)?;
        Ok(number)
    })
}

/// Record a chat `id`, named by its ID, with nothing besides its row in
/// `spaces`, for a test whose rows in other tables name it.
pub fn bare_space(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    db.execute(
        "INSERT INTO spaces(id,record,number) VALUES (?1,?2,?3)",
        params![
            id,
            space_record(id.as_str()),
            crate::spaces::free_number(&db.read())?
        ],
    )?;
    put_row_records(db, id)?;
    crate::journal::created(db, id)
}

/// The record of a space named `name`, without a mode, created at 0.
pub fn space_record(name: &str) -> Json<crate::space_records::SpaceRecord> {
    Json::new(crate::space_records::StoredSpace {
        name: name.to_owned().into(),
        mode: None,
        created_at: shoal_protocol::time::UnixTime::from_seconds(0),
        hidden: false,
    })
}

/// Run `record` in a savepoint of its own, which on a connection outside a
/// transaction is one: a space's kind row goes in before its `spaces` row,
/// whose creation the journal records from both, so the key between them
/// holds only at its end.
fn in_savepoint<T>(db: &Connection, record: impl FnOnce() -> Result<T>) -> Result<T> {
    db.execute_batch("SAVEPOINT seed")?;
    let recorded = record();
    match &recorded {
        Ok(_) => db.execute_batch("RELEASE seed")?,
        Err(_) => db.execute_batch("ROLLBACK TO seed; RELEASE seed")?,
    }
    recorded
}

/// Refuse a seeded space that lists accesses to worktrees, which
/// shoal-spaces records as its own records: a test records them through
/// it.
fn accesses<P: shoal_protocol::model::RepositoryPart>(space: &Space<P>) -> Result<()> {
    ensure!(
        space.accesses.is_empty(),
        "a seed records no accesses; record them through shoal-spaces"
    );
    Ok(())
}

/// The row in `spaces`, with the `root_dir` of a space without a
/// repository.
fn space<P: shoal_protocol::model::RepositoryPart>(
    db: &Write<'_>,
    space: &Space<P>,
    root_dir: Option<&str>,
) -> Result<SpaceNumber> {
    let number = crate::spaces::free_number(&db.read())?;
    db.execute(
        "INSERT INTO spaces(id,repository_id,record,narrowing,root_dir,disposable,number)
            VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            space.id,
            space.repository.repository_id(),
            Json::<crate::space_records::SpaceRecord>::new(crate::space_records::StoredSpace {
                name: space.name.clone(),
                mode: space.mode.clone(),
                created_at: shoal_protocol::time::UnixTime::from_seconds(0),
                hidden: space.hidden,
            }),
            narrowing_column(&space.narrowing),
            root_dir,
            space.disposable,
            number,
        ],
    )?;
    put_row_records(db, &space.id)?;
    crate::journal::created(db, &space.id)?;
    Ok(number)
}

/// Record `execution` in place of its earlier record, or else after the
/// executions recorded before it.
pub fn execution(tx: &Write<'_>, execution: &Execution) -> Result<()> {
    let writer = ExecutionWriter::new();
    let earlier = crate::executions::get(&tx.state(), &execution.id).map(|earlier| earlier.number);
    let number = earlier.unwrap_or_else(|| crate::kind_ids::next(tx, &writer));
    tx.put(&writer, RecordedExecution::of(execution, number));
    Ok(())
}

/// Forget the execution `id`, as its finish does.
pub fn ended_execution(tx: &Write<'_>, id: &ExecutionId) -> Result<()> {
    tx.remove(&ExecutionWriter::new(), &crate::Key::new(id.as_str()));
    Ok(())
}

/// Forget the executions of the space `space`, as their ends do.
pub fn ended_space_executions(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    let state = tx.state();
    for execution in crate::executions::of_space(&state, space) {
        ended_execution(tx, &execution.id)?;
    }
    Ok(())
}

/// Record the execution `id` of the space `space` in `state`, which
/// registered nothing of its processes or agent.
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

/// Record the space `child` below `parent`, or top-level below space 0,
/// which the journal records as a move when the space had another.
pub fn parent(db: &Write<'_>, child: &SpaceId, parent: &SpaceId) -> Result<()> {
    let before = crate::parent_records::parent_id(&db.state(), child);
    match parent.is_root() {
        true => unlink(db, child),
        false => link(
            db,
            crate::parent_records::ParentLink {
                space_id: child.clone(),
                parent_id: parent.clone(),
                elsewhere: None,
            },
        ),
    }
    crate::journal::relinked(db, child, before.as_ref())
}

/// Record `link` as it is, which journals nothing, for a test of what the
/// journal makes of a link.
pub fn link(db: &Write<'_>, link: crate::parent_records::ParentLink) {
    db.put(&crate::parent_records::ParentWriter::new(), link);
}

/// Make the space `id` top-level, which journals nothing.
pub fn unlink(db: &Write<'_>, id: &SpaceId) {
    let writer = crate::parent_records::ParentWriter::new();
    db.remove(&writer, &crate::Key::new(id.as_str()));
}

/// Have the request `request` of the repository `repository`, as a proposed
/// issue of a removed space, keep the space's number `number`.
pub fn number_hold(
    db: &Connection,
    request: &str,
    repository: &str,
    number: SpaceNumber,
) -> Result<()> {
    db.execute(
        "INSERT INTO space_number_holds(request_id,repository_id,number) VALUES (?1,?2,?3)",
        params![request, repository, number],
    )?;
    Ok(())
}

/// Record a file named `name` that the user attached to the space `space`
/// with a thread's post, kept at `path`; its record's ID.
pub fn space_file(db: &Connection, space: &SpaceId, name: &str, path: &Path) -> Result<i64> {
    let record = crate::space_files::StoredSpaceFile {
        space: space.as_str().to_owned().into(),
        source: shoal_protocol::files::FileSource::Thread,
        name: name.to_owned(),
        title: None,
        bytes: 0,
        created_at: shoal_protocol::time::UnixTime::from_seconds(1),
    };
    db.execute(
        "INSERT INTO space_files(space_id,path,attached_by,parent_id,record)
            VALUES (?1,?2,'{\"kind\":\"user\"}',?3,?4)",
        params![
            space,
            path.to_string_lossy(),
            SpaceId::ROOT,
            Json::<crate::space_files::SpaceFileRecord>::new(record)
        ],
    )?;
    Ok(db.last_insert_rowid())
}

/// Journal `details` as the journal stores an event, whether or not its
/// space is still recorded, and return its sequence number.
pub fn space_event(db: &Connection, details: &EventDetails) -> Result<i64> {
    Ok(crate::journal::store_space_event(db, details)?.get())
}

/// [`space_event`] as an event recorded `at`.
pub fn space_event_at(
    db: &Connection,
    details: &EventDetails,
    at: shoal_protocol::time::UnixTime,
) -> Result<i64> {
    Ok(crate::journal::store_space_event_at(db, details, at)?.get())
}

#[cfg(test)]
mod tests;

/// Record that the workspace `id` of the repository `repository` was
/// removed, with a removal record that expires in a minute and holds
/// nothing a test reads.
pub fn removal_record(db: &Connection, id: &SpaceId, repository: &str) -> Result<()> {
    db.execute(
        "INSERT INTO removed_spaces(space_id,repository_id,expires_at,record)
            VALUES (?1,?2,unixepoch()+60,'{}')",
        params![id, repository],
    )?;
    Ok(())
}

/// Give the workspace `id` the error `error`, or none.
pub fn set_workspace_error(db: &Write<'_>, id: &SpaceId, error: Option<&str>) -> Result<()> {
    let mut stored = crate::workspace_records::stored(&db.state(), id).unwrap_or_default();
    stored.error = error.map(str::to_owned);
    db.execute(
        "UPDATE workspaces SET record=?2 WHERE id=?1",
        params![
            id,
            Json::<crate::workspace_records::WorkspaceRecord>::new(stored)
        ],
    )?;
    put_row_records(db, id)
}

/// Forget the space `id` and its workspace, as a removal that keeps no
/// removal record leaves them.
pub fn forget_space(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    db.execute("DELETE FROM spaces WHERE id=?1", [id])?;
    put_row_records(db, id)
}

/// Record that the workspace `id` builds on the workspace `base`.
pub fn stack(db: &Write<'_>, id: &SpaceId, base: &SpaceId) -> Result<()> {
    db.execute(
        "UPDATE workspaces SET base_workspace_id=?2 WHERE id=?1",
        params![id, base],
    )?;
    put_row_records(db, id)
}

/// Record that the workspace `id` builds on no workspace.
pub fn unstack(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    db.execute(
        "UPDATE workspaces SET base_workspace_id=NULL WHERE id=?1",
        [id],
    )?;
    put_row_records(db, id)
}

/// Record the worktree of the workspace `id` at `path`.
pub fn worktree_path(db: &Write<'_>, id: &SpaceId, path: &Path) -> Result<()> {
    db.execute(
        "UPDATE workspaces SET path=?2 WHERE id=?1",
        params![id, path.to_string_lossy()],
    )?;
    put_row_records(db, id)
}

/// Record whether the setup of the workspace `id` finished.
pub fn setup_finished(db: &Write<'_>, id: &SpaceId, finished: bool) -> Result<()> {
    db.execute(
        "UPDATE workspaces SET setup_finished=?2 WHERE id=?1",
        params![id, finished],
    )?;
    put_row_records(db, id)
}

/// Record `reference` as the ref the workspace `id` took its base from.
pub fn base_ref(db: &Write<'_>, id: &SpaceId, reference: &str) -> Result<()> {
    db.execute(
        "UPDATE workspaces SET base_ref=?2 WHERE id=?1",
        params![id, reference],
    )?;
    put_row_records(db, id)
}

/// Put the records of every row of `spaces` and `workspaces`, for a test
/// that writes the rows in SQL, as the journal's triggers need until they
/// move to the writers.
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

/// Put the records of the space `id` and its workspace as their rows hold
/// them, as `shoal-spaces` does after each write of the rows until the
/// records alone keep the spaces.
pub(super) fn put_row_records(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    let (space, workspace) = crate::spaces::row_records(db, id)?;
    let key = crate::Key::new(id.as_str());
    match space {
        Some(space) => db.put(&SpaceWriter::new(), space),
        None => _ = db.remove(&SpaceWriter::new(), &key),
    }
    match workspace {
        Some(workspace) => db.put(&WorkspaceWriter::new(), workspace),
        None => _ = db.remove(&WorkspaceWriter::new(), &key),
    }
    Ok(())
}
