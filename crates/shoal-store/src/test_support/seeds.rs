//! The rows of the shared tables a test records, each holding what its
//! record gives and else the least the schema accepts, so that no test
//! writes the columns of another subsystem's table itself.
use std::path::Path;

use anyhow::{Result, bail};
use rusqlite::{Connection, params};
use shoal_ids::{
    execution_ids::ExecutionId,
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    events::EventDetails,
    item_numbers::ItemNumber,
    model::{Checkout, Execution, Head, Repository, Space, Workspace},
    state::ExecutionState,
    test_support,
};

use crate::executions::{ExecutionRecord, StoredExecution};
use crate::records::Json;
use crate::{made_for_column, narrowing_column};

/// Record `repository`, unless a repository of its ID is recorded, under
/// the smallest number free in place of the record's.
pub fn repository(db: &Connection, repository: &Repository) -> Result<()> {
    let number = crate::free_repository_number(db)?;
    db.execute(
        "INSERT INTO repositories(id,number,path,name,contribution,record)
            VALUES (?1,?6,?2,?3,?4,?5) ON CONFLICT(id) DO NOTHING",
        params![
            repository.id,
            repository.path.to_str(),
            repository.name,
            repository.contribution,
            crate::repository_record(repository),
            number,
        ],
    )?;
    Ok(())
}

/// Record `workspace`, whose worktree Git created and whose setup has yet
/// to finish, and return the number the store gives it in place of the
/// record's.
pub fn workspace(db: &Connection, workspace: &Workspace) -> Result<SpaceNumber> {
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
            record,base_commit,base_ref,git_dir,setup_skipped)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                workspace.id,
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
            ],
        )?;
        let number = space(db, workspace, None)?;
        reads(db, workspace)?;
        Ok(number)
    })
}

/// Record a ready workspace `id` on the branch `branch` at `/work/<id>`, of
/// the repository `repository` at `/<repository>`, which it records unless
/// it is recorded.
pub fn ready_workspace(
    db: &Connection,
    repository: &str,
    id: &str,
    branch: &str,
) -> Result<Workspace> {
    let checkout = Path::new("/").join(repository);
    self::repository(db, &test_support::repository(repository, &checkout))?;
    let path = Path::new("/work").join(id);
    let mut recorded = test_support::workspace(id, repository, branch, &path);
    recorded.number = workspace(db, &recorded)?;
    Ok(recorded)
}

/// Record `chat` and return the number the store gives it in place of the
/// record's.
pub fn chat(db: &Connection, chat: &Space) -> Result<SpaceNumber> {
    in_savepoint(db, || {
        let root_dir = chat.workdir.root_dir().and_then(Path::to_str);
        let number = space(db, chat, root_dir)?;
        reads(db, chat)?;
        Ok(number)
    })
}

/// Record a chat `id`, named by its ID, with nothing besides its row in
/// `spaces`, for a test whose rows in other tables name it.
pub fn bare_space(db: &Connection, id: &SpaceId) -> Result<()> {
    db.execute(
        "INSERT INTO spaces(id,record,number)
            VALUES (?1,?2,(SELECT number FROM free_space_number))",
        params![id, space_record(id.as_str())],
    )?;
    top_level(db, id)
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

/// Record the space `id` below space 0, as each new space starts.
fn top_level(db: &Connection, id: &SpaceId) -> Result<()> {
    db.execute(
        "INSERT OR IGNORE INTO space_parents(space_id,parent_id) VALUES (?1,?2)",
        [id, &SpaceId::root()],
    )?;
    Ok(())
}

/// Record that the space `space` links the issue at `url` as assigned.
pub fn assigned_issue(db: &Connection, space: &SpaceId, url: &str) -> Result<()> {
    db.execute(
        "INSERT INTO space_issue(space_id,url) VALUES (?1,?2)",
        params![space, url],
    )?;
    Ok(())
}

/// Run `record` in a savepoint of its own, which on a connection outside a
/// transaction is one: a space's kind row goes in before its `spaces` row,
/// which journals both, so the key between them holds only at its end.
fn in_savepoint<T>(db: &Connection, record: impl FnOnce() -> Result<T>) -> Result<T> {
    db.execute_batch("SAVEPOINT seed")?;
    let recorded = record();
    match &recorded {
        Ok(_) => db.execute_batch("RELEASE seed")?,
        Err(_) => db.execute_batch("ROLLBACK TO seed; RELEASE seed")?,
    }
    recorded
}

/// The rows that say which worktrees `space` reads.
fn reads<P: shoal_protocol::model::RepositoryPart>(
    db: &Connection,
    space: &Space<P>,
) -> Result<()> {
    for read in &space.reads {
        db.execute(
            "INSERT INTO space_reads(reader_id,read_id) VALUES (?1,?2)",
            [&space.id, &read.id],
        )?;
    }
    Ok(())
}

/// The row in `spaces`, with the `root_dir` of a space without a
/// repository.
fn space<P: shoal_protocol::model::RepositoryPart>(
    db: &Connection,
    space: &Space<P>,
    root_dir: Option<&str>,
) -> Result<SpaceNumber> {
    let number = db.query_row(
        "INSERT INTO spaces(id,repository_id,record,narrowing,root_dir,disposable,number)
            VALUES (?1,?2,?3,?4,?5,?6,(SELECT number FROM free_space_number))
            RETURNING number",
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
        ],
        |row| row.get(0),
    )?;
    top_level(db, &space.id)?;
    Ok(number)
}

/// Record `execution`.
pub fn execution(db: &Connection, execution: &Execution) -> Result<()> {
    db.execute(
        "INSERT INTO executions(id,space_id,state,record) VALUES (?1,?2,?3,?4)",
        params![
            execution.id,
            execution.space_id,
            execution.state,
            Json::<ExecutionRecord>::new(StoredExecution::of(execution)),
        ],
    )?;
    Ok(())
}

/// Delete the execution `id`'s records, as its finish does.
pub fn ended_execution(db: &Connection, id: &ExecutionId) -> Result<()> {
    db.execute("DELETE FROM executions WHERE id=?1", [id])?;
    Ok(())
}

/// Record the execution `id` of the space `space` in `state`, which
/// registered nothing of its processes or agent.
pub fn bare_execution(
    db: &Connection,
    id: &str,
    space: &SpaceId,
    state: ExecutionState,
) -> Result<()> {
    let mut recorded = test_support::execution(id, space.as_str());
    recorded.state = state;
    execution(db, &recorded)
}

/// Record the space `child` below `parent`.
pub fn parent(db: &Connection, child: &SpaceId, parent: &SpaceId) -> Result<()> {
    db.execute(
        "INSERT INTO space_parents(space_id,parent_id) VALUES (?1,?2)
            ON CONFLICT(space_id) DO UPDATE SET parent_id=excluded.parent_id",
        [child, parent],
    )?;
    Ok(())
}

/// Record a move of the space `space` to a file, which takes only that
/// space, in its first phase.
pub fn moving(db: &Connection, space: &SpaceId) -> Result<()> {
    in_savepoint(db, || {
        db.execute(
            "INSERT INTO space_operations(subject,kind,state,record)
                VALUES (?1,'move','packing','{\"destination\":{\"kind\":\"file\",
                    \"path\":\"/moving.shoal\"},\"ticket\":\"ticket\",
                    \"carrying\":\"subtree\",\"unsaved\":\"all\"}')",
            [space],
        )?;
        db.execute(
            "INSERT INTO moving_spaces(space_id,operation_id) VALUES (?1,?2)",
            rusqlite::params![space, db.last_insert_rowid()],
        )?;
        Ok(())
    })
}

/// Record the pending approval request `key` of the space `space` for
/// `target_key` and `name`, numbered `number`, whose record holds nothing
/// a test reads.
pub fn access_request(
    db: &Connection,
    key: &str,
    space: &SpaceId,
    (target_key, name): (&str, &str),
    number: ItemNumber,
) -> Result<()> {
    db.execute(
        "INSERT INTO access_requests(id,space_id,target_key,name,status,record,space_number,
                number,decider)
            VALUES (?1,?2,?3,?4,'pending','{}',?5,?6,?7)",
        params![
            key,
            space,
            target_key,
            name,
            number.space,
            number.item,
            SpaceId::ROOT
        ],
    )?;
    Ok(())
}

/// Record the pending issue proposal `key` of the space `proposer`, which
/// the repository `repository` owns, numbered `number`.
pub fn issue_proposal(
    db: &Connection,
    key: &str,
    repository: &RepositoryId,
    proposer: &SpaceId,
    number: ItemNumber,
) -> Result<()> {
    db.execute(
        "INSERT INTO access_requests(id,repository_id,proposer_id,target_key,name,status,record,
                space_number,number,decider)
            VALUES (?1,?2,?3,'issue_open','issue','pending','{}',?4,?5,?6)",
        params![
            key,
            repository,
            proposer,
            number.space,
            number.item,
            SpaceId::ROOT
        ],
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

/// Record the work of the space `id` as done, with a completion whose
/// record holds nothing a test reads, and journal it as its writer does.
pub fn done(db: &Connection, id: &SpaceId) -> Result<()> {
    db.execute(
        r#"INSERT INTO space_completion(space_id,record) VALUES (?1,
            '{"head":"0000000000000000000000000000000000000000","cleanup":false,"integrated":false,
                "cause":"manual"}')"#,
        [id],
    )?;
    crate::journal::record_caused(
        db,
        id,
        shoal_protocol::events::SpaceEvent::Completed,
        Some(shoal_protocol::model::EventCause::Manual),
        None,
    )?;
    Ok(())
}

/// Mark the space `id` itself ready for review.
pub fn ready_mark(db: &Connection, id: &SpaceId) -> Result<()> {
    db.execute(
        r#"INSERT INTO space_review(space_id,url,kind,record) VALUES (?1,'',NULL,'{"created_at":0}')"#,
        [id],
    )?;
    Ok(())
}

/// Record that the workspace `id` of the repository `repository` was
/// removed, with a removal record that expires in a minute and holds
/// nothing a test reads.
pub fn removal_record(db: &Connection, id: &SpaceId, repository: &str) -> Result<()> {
    db.execute(
        "INSERT INTO removed_spaces(space_id,repository_id,chat,expires_at,record)
            VALUES (?1,?2,0,unixepoch()+60,'{}')",
        params![id, repository],
    )?;
    Ok(())
}

/// Give the workspace `id` the error `error`, or none.
pub fn set_workspace_error(db: &Connection, id: &SpaceId, error: Option<&str>) -> Result<()> {
    let mut stored = crate::workspace_records::stored(db, id)?.unwrap_or_default();
    stored.error = error.map(str::to_owned);
    db.execute(
        "UPDATE workspaces SET record=?2 WHERE id=?1",
        params![
            id,
            Json::<crate::workspace_records::WorkspaceRecord>::new(stored)
        ],
    )?;
    Ok(())
}
