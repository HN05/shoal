//! The Rust of the migrations that move the spaces schema's tables into
//! the store's records. Each builds its records as JSON in the shape the
//! kinds had at that migration, which later changes to the kinds' types
//! leave alone.
use anyhow::{Result, bail};
use rusqlite::{Connection, Row};
use serde_json::{Map, Value};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{
    Key,
    kinds::{kept_moved, put_moved, remove_moved},
};

/// Append a record for each row of the first tables to move into records,
/// before those tables go.
pub(super) fn move_first_records(db: &Connection) -> Result<()> {
    move_graces(db)?;
    move_numberings(db)?;
    move_marks(db)?;
    move_section_items(db)?;
    move_pair_checks(db)?;
    move_priorities(db)?;
    move_holds(db)?;
    move_kept_branches(db)?;
    move_conflict_checks(db)?;
    move_moved_parents(db)?;
    move_dependency_removals(db)?;
    move_dependency_writes(db)
}

/// Each grace period. Whether a pass claimed it stays behind: the pass
/// after the upgrade claims it again.
fn move_graces(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,record FROM cleanup_grace")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let mut grace = object(row, 1)?;
        grace.insert("space_id".into(), Value::from(space.as_str()));
        put_space(db, "cleanup_grace", space, &grace)?;
    }
    Ok(())
}

/// Each workspace's checkpoint numbering.
fn move_numberings(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT workspace_id,record FROM checkpoint_numbers")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let workspace: String = row.get(0)?;
        let mut numbering = object(row, 1)?;
        numbering.insert("workspace_id".into(), Value::from(workspace.as_str()));
        put_space(db, "checkpoint_numbers", workspace, &numbering)?;
    }
    Ok(())
}

/// Each turn's mark: a post in its thread, or its alert.
fn move_marks(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT execution_id,thread_id,alert FROM chat_marks")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let execution: String = row.get(0)?;
        let mut mark = Map::new();
        mark.insert("execution_id".into(), Value::from(execution.as_str()));
        match row.get::<_, Option<i64>>(1)? {
            Some(thread) => mark.insert("post".into(), Value::from(thread)),
            None => mark.insert("alert".into(), Value::Object(object(row, 2)?)),
        };
        put_moved(db, "chat_marks", &Key::new(execution), None, &mark)?;
    }
    Ok(())
}

/// Each item whose blocker section waits to be written.
fn move_section_items(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT item,pending FROM blocker_section_items")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let item: String = row.get(0)?;
        let mut queued = Map::new();
        queued.insert("item".into(), Value::from(item.as_str()));
        if row.get::<_, bool>(1)? {
            queued.insert("pending".into(), Value::from(true));
        }
        put_moved(db, "blocker_section_items", &Key::new(item), None, &queued)?;
    }
    Ok(())
}

/// Each pair's check, with the workspace it reports to and the other side.
fn move_pair_checks(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT workspace_id,other_id,record FROM conflicts_between_spaces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (workspace, other): (String, String) = (row.get(0)?, row.get(1)?);
        let mut check = object(row, 2)?;
        check.insert("workspace_id".into(), Value::from(workspace.as_str()));
        check.insert("other_id".into(), Value::from(other.as_str()));
        let key = Key::of(&[&workspace, &other]);
        let space = SpaceId::from(workspace);
        put_moved(db, "conflicts_between_spaces", &key, Some(&space), &check)?;
    }
    Ok(())
}

/// Each priority set on a space.
fn move_priorities(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,priority FROM space_priority")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let mut priority = Map::new();
        priority.insert("space_id".into(), Value::from(space.as_str()));
        priority.insert("priority".into(), Value::from(row.get::<_, u8>(1)?));
        put_space(db, "space_priority", space, &priority)?;
    }
    Ok(())
}

/// Each hold on a space, with who placed it.
fn move_holds(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,name,placed_by,record FROM space_holds")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, name): (String, String) = (row.get(0)?, row.get(1)?);
        let mut hold = object(row, 3)?;
        hold.insert("space_id".into(), Value::from(space.as_str()));
        hold.insert("name".into(), Value::from(name.as_str()));
        hold.insert("placed_by".into(), Value::from(row.get::<_, String>(2)?));
        let key = Key::of(&[&space, &name]);
        put_moved(db, "space_holds", &key, Some(&SpaceId::from(space)), &hold)?;
    }
    Ok(())
}

/// Each branch removal kept, with its repository and name.
fn move_kept_branches(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT repository_id,branch,record FROM kept_branches")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (repository, branch): (String, String) = (row.get(0)?, row.get(1)?);
        let mut kept = object(row, 2)?;
        kept.insert("repository_id".into(), Value::from(repository.as_str()));
        kept.insert("branch".into(), Value::from(branch.as_str()));
        let key = Key::of(&[&repository, &branch]);
        put_moved(db, "kept_branches", &key, None, &kept)?;
    }
    Ok(())
}

/// Each workspace's last check against its default conflict target.
fn move_conflict_checks(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT workspace_id,record FROM changed_on_both_sides")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let workspace: String = row.get(0)?;
        let mut check = object(row, 1)?;
        check.insert("workspace_id".into(), Value::from(workspace.as_str()));
        put_space(db, "changed_on_both_sides", workspace, &check)?;
    }
    Ok(())
}

/// Each space a move left here, with the space it was below.
fn move_moved_parents(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,parent_id FROM moved_parents")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, parent): (String, String) = (row.get(0)?, row.get(1)?);
        let mut moved = Map::new();
        moved.insert("space_id".into(), Value::from(space.as_str()));
        moved.insert("parent_id".into(), Value::from(parent));
        put_space(db, "moved_parents", space, &moved)?;
    }
    Ok(())
}

/// Each queued removal of a dependency Shoal wrote, with whether the forge
/// started on it.
fn move_dependency_removals(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT issue,blocker,started FROM blocker_dependency_removals")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (issue, blocker): (String, String) = (row.get(0)?, row.get(1)?);
        let mut removal = Map::new();
        removal.insert("issue".into(), Value::from(issue.as_str()));
        removal.insert("blocker".into(), Value::from(blocker.as_str()));
        if row.get::<_, bool>(2)? {
            removal.insert("started".into(), Value::from(true));
        }
        let key = Key::of(&[&issue, &blocker]);
        put_moved(db, "blocker_dependency_removals", &key, None, &removal)?;
    }
    Ok(())
}

/// Each dependency Shoal asked the forge to write without recording its
/// answer.
fn move_dependency_writes(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT issue,blocker FROM blocker_dependency_writes")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (issue, blocker): (String, String) = (row.get(0)?, row.get(1)?);
        let mut attempt = Map::new();
        attempt.insert("issue".into(), Value::from(issue.as_str()));
        attempt.insert("blocker".into(), Value::from(blocker.as_str()));
        let key = Key::of(&[&issue, &blocker]);
        put_moved(db, "blocker_dependency_writes", &key, None, &attempt)?;
    }
    Ok(())
}

/// Append a record for each row of the second tables to move into records,
/// before those tables go.
pub(super) fn move_second_records(db: &Connection) -> Result<()> {
    move_progress(db)?;
    move_waiting_preparations(db)?;
    move_removed_operations(db)?;
    move_merges(db)
}

/// Each space's progress, with its blockers in order.
fn move_progress(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,record,published FROM space_progress")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let mut progress = object(row, 1)?;
        progress.insert("space_id".into(), Value::from(space.as_str()));
        if row.get::<_, bool>(2)? {
            progress.insert("published".into(), Value::from(true));
        }
        let blockers = blockers_of(db, &space)?;
        if !blockers.is_empty() {
            progress.insert("blockers".into(), Value::Array(blockers));
        }
        put_space(db, "space_progress", space, &progress)?;
    }
    Ok(())
}

/// The blockers of the space `space` in order, each with the step it
/// blocks.
fn blockers_of(db: &Connection, space: &str) -> Result<Vec<Value>> {
    let mut statement = db.prepare(
        "SELECT record,step_key,step_name FROM space_blockers WHERE space_id=?1 ORDER BY position",
    )?;
    let mut rows = statement.query([space])?;
    let mut blockers = Vec::new();
    while let Some(row) = rows.next()? {
        let mut blocker = object(row, 0)?;
        if let Some(key) = row.get::<_, Option<String>>(1)? {
            blocker.insert("step_key".into(), Value::from(key));
        }
        if let Some(name) = row.get::<_, Option<String>>(2)? {
            blocker.insert("step_name".into(), Value::from(name));
        }
        blockers.push(Value::Object(blocker));
    }
    Ok(blockers)
}

/// Each workspace's preparation that waits, with its steps, environment,
/// scope and what it waits for.
fn move_waiting_preparations(db: &Connection) -> Result<()> {
    let mut statement = db.prepare(
        "SELECT workspace_id,steps,env,scope_space_id,for_agent,waits FROM waiting_preparations",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let workspace: String = row.get(0)?;
        let mut waiting = Map::new();
        waiting.insert("workspace_id".into(), Value::from(workspace.as_str()));
        waiting.insert("steps".into(), Value::Object(object(row, 1)?));
        if row.get::<_, Option<String>>(2)?.is_some() {
            waiting.insert("env".into(), Value::Object(object(row, 2)?));
        }
        if let Some(scope) = row.get::<_, Option<String>>(3)? {
            waiting.insert("scope_space_id".into(), Value::from(scope));
        }
        if row.get::<_, bool>(4)? {
            waiting.insert("for_agent".into(), Value::from(true));
        }
        waiting.insert("waits".into(), Value::Object(object(row, 5)?));
        put_space(db, "waiting_preparations", workspace, &waiting)?;
    }
    Ok(())
}

/// Each operation on a removed space's record, under its ID, with the last
/// ID the table gave, which the kind goes on from.
fn move_removed_operations(db: &Connection) -> Result<()> {
    move_operations(db, "removed_space_operations")
}

/// Append a record of the operations kind of the same name for each row of
/// the operations table `table`, under its ID, with the last ID the table
/// gave, which the kind goes on from.
fn move_operations(db: &Connection, table: &str) -> Result<()> {
    let mut statement = db.prepare(&format!(
        "SELECT id,subject,kind,state,claim,record,created_at FROM {table}"
    ))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let mut operation = Map::new();
        operation.insert("id".into(), Value::from(id));
        operation.insert("subject".into(), Value::from(row.get::<_, String>(1)?));
        operation.insert("kind".into(), Value::from(row.get::<_, String>(2)?));
        operation.insert("state".into(), Value::from(row.get::<_, String>(3)?));
        if let Some(claim) = row.get::<_, Option<i64>>(4)? {
            operation.insert("claim".into(), Value::from(claim));
        }
        operation.insert("record".into(), Value::Object(object(row, 5)?));
        operation.insert("created_at".into(), Value::from(row.get::<_, i64>(6)?));
        let key = shoal_store::operation_kinds::key(row.get(0)?);
        put_moved(db, table, &key, None, &operation)?;
    }
    move_last_id(db, table)
}

/// Append the last ID the table `table` gave as that of the kind of the
/// same name, which goes on from it. A table that gave none leaves the kind
/// to number from 1, as a new database's does.
fn move_last_id(db: &Connection, table: &str) -> Result<()> {
    let last: i64 = db.query_row(
        "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name=?1),0)",
        [table],
        |row| row.get(0),
    )?;
    if last == 0 {
        return Ok(());
    }
    shoal_store::kind_ids::moved(db, table, last)
}

/// Each local merge, under its ID, with the last ID the table gave, which
/// the kind goes on from.
fn move_merges(db: &Connection) -> Result<()> {
    const KIND: &str = "merges";
    let mut statement = db.prepare("SELECT id,repository_id,method,record FROM merges")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let mut merge = object(row, 3)?;
        merge.insert("id".into(), Value::from(id));
        merge.insert(
            "repository_id".into(),
            Value::from(row.get::<_, String>(1)?),
        );
        merge.insert("method".into(), Value::from(row.get::<_, String>(2)?));
        put_moved(db, KIND, &Key::new(format!("{id:020}")), None, &merge)?;
    }
    move_last_id(db, KIND)
}

/// Append a record for each checkpoint, before its table goes.
pub(super) fn move_checkpoints(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT workspace_id,number,repository_id,expires_at,record FROM checkpoints")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let workspace: String = row.get(0)?;
        let number: i64 = row.get(1)?;
        let mut checkpoint = object(row, 4)?;
        checkpoint.insert("workspace_id".into(), Value::from(workspace.as_str()));
        checkpoint.insert("number".into(), Value::from(number));
        checkpoint.insert(
            "repository_id".into(),
            Value::from(row.get::<_, String>(2)?),
        );
        checkpoint.insert("expires_at".into(), Value::from(row.get::<_, i64>(3)?));
        let key = Key::of(&[workspace.as_str(), &format!("{number:020}")]);
        let space = SpaceId::from(workspace);
        put_moved(db, "checkpoints", &key, Some(&space), &checkpoint)?;
    }
    Ok(())
}

/// Append a record for each row of the core tables that keep spaces'
/// records. Core keeps the tables, unread, until the floor passes this
/// migration.
pub(super) fn move_core_records(db: &Connection) -> Result<()> {
    move_space_reads(db)?;
    move_branch_intents(db)?;
    move_ready_marks(db)
}

/// Append a record for each operation on a space, under its ID, with the
/// last ID the table gave, which the kind goes on from, and one for each
/// space a move takes. Core keeps the tables, unread, until the floor
/// passes this migration.
pub(super) fn move_space_operations(db: &Connection) -> Result<()> {
    move_operations(db, "space_operations")?;
    move_taken_spaces(db)
}

/// Append a record for each space's completion. Core keeps the table,
/// unread, until the floor passes this migration.
pub(super) fn move_completions(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,record FROM space_completion")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let mut completion = object(row, 1)?;
        completion.insert("space_id".into(), Value::from(space.as_str()));
        put_space(db, "space_completion", space, &completion)?;
    }
    Ok(())
}

/// Each pending worktree's plan, which its workspace's row kept.
pub(super) fn move_pending_plans(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT id,pending_plan FROM workspaces WHERE pending_plan IS NOT NULL")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let workspace: String = row.get(0)?;
        let mut plan = object(row, 1)?;
        plan.insert("workspace_id".into(), Value::from(workspace.as_str()));
        put_space(db, "pending_plans", workspace, &plan)?;
    }
    Ok(())
}

/// What each removal record keeps beside core's record of its removed
/// space.
pub(super) fn move_removal_records(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,record FROM removed_spaces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let mut removal = object(row, 1)?;
        removal.insert("space_id".into(), Value::from(space.as_str()));
        put_space(db, "removal_records", space, &removal)?;
    }
    Ok(())
}

/// Each space a move takes.
fn move_taken_spaces(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,operation_id FROM moving_spaces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let space: String = row.get(0)?;
        let operation: shoal_store::operations::OperationId = row.get(1)?;
        let mut taken = Map::new();
        taken.insert("space_id".into(), Value::from(space.as_str()));
        taken.insert("operation_id".into(), Value::from(row.get::<_, i64>(1)?));
        let key = shoal_store::operation_kinds::key(operation);
        let key = Key::of(&[&space, key.as_str()]);
        put_moved(
            db,
            "moving_spaces",
            &key,
            Some(&SpaceId::from(space)),
            &taken,
        )?;
    }
    Ok(())
}

/// Each space that reads a workspace's worktree.
fn move_space_reads(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT reader_id,read_id FROM space_reads")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (reader, read): (String, String) = (row.get(0)?, row.get(1)?);
        let mut reading = Map::new();
        reading.insert("reader_id".into(), Value::from(reader.as_str()));
        reading.insert("read_id".into(), Value::from(read.as_str()));
        let key = Key::of(&[&reader, &read]);
        put_moved(
            db,
            "space_reads",
            &key,
            Some(&SpaceId::from(reader)),
            &reading,
        )?;
    }
    Ok(())
}

/// Each workspace's unfinished branch change.
fn move_branch_intents(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT workspace_id,kind,record FROM workspace_renames")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let workspace: String = row.get(0)?;
        let mut intent = object(row, 2)?;
        intent.insert("workspace_id".into(), Value::from(workspace.as_str()));
        intent.insert("kind".into(), Value::from(row.get::<_, String>(1)?));
        put_space(db, "workspace_renames", workspace, &intent)?;
    }
    Ok(())
}

/// Each ready mark, a space's own under the empty URL. Appending journals
/// nothing, so the marks' events stay as the table's triggers wrote them.
fn move_ready_marks(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT space_id,url,kind,record FROM space_review")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (space, url): (String, String) = (row.get(0)?, row.get(1)?);
        let mut mark = object(row, 3)?;
        mark.insert("space_id".into(), Value::from(space.as_str()));
        if !url.is_empty() {
            mark.insert("url".into(), Value::from(url.as_str()));
        }
        if let Some(kind) = row.get::<_, Option<String>>(2)? {
            mark.insert("kind".into(), Value::from(kind));
        }
        let key = Key::of(&[&space, &url]);
        put_moved(db, "space_review", &key, Some(&SpaceId::from(space)), &mark)?;
    }
    Ok(())
}

/// Give each space write access to its worktree, which it holds, and turn
/// each reading of another space's worktree into read access, which leaves
/// the readings' kind empty. A worktree keeps its space's ID as its own.
pub(super) fn grant_worktree_accesses(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT id FROM workspaces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        put_access(db, &id, &id, "write", true)?;
    }
    for (key, reading) in kept_moved::<Map<String, Value>>(db, "space_reads")? {
        let (Some(reader), Some(read)) = (
            reading.get("reader_id").and_then(Value::as_str),
            reading.get("read_id").and_then(Value::as_str),
        ) else {
            bail!("a reading {key} that names no reader or no worktree");
        };
        put_access(db, reader, read, "read", false)?;
        remove_moved(
            db,
            "space_reads",
            &key,
            Some(&SpaceId::from(reader.to_owned())),
        )?;
    }
    Ok(())
}

/// Append the access of `space` to `worktree`.
fn put_access(
    db: &Connection,
    space: &str,
    worktree: &str,
    access: &str,
    hold: bool,
) -> Result<()> {
    let mut record = Map::new();
    record.insert("space_id".into(), Value::from(space));
    record.insert("worktree_id".into(), Value::from(worktree));
    record.insert("access".into(), Value::from(access));
    if hold {
        record.insert("hold".into(), Value::from(true));
    }
    let key = Key::of(&[space, worktree]);
    put_moved(
        db,
        "worktree_accesses",
        &key,
        Some(&SpaceId::from(space.to_owned())),
        &record,
    )
}

/// Append `record` as the record of `kind` that the space `space` keys.
fn put_space(
    db: &Connection,
    kind: &str,
    space: String,
    record: &Map<String, Value>,
) -> Result<()> {
    let key = Key::new(space.as_str());
    put_moved(db, kind, &key, Some(&SpaceId::from(space)), record)
}

/// The JSON object column `at` of `row` holds.
fn object(row: &Row<'_>, at: usize) -> Result<Map<String, Value>> {
    let value: Value = serde_json::from_str(&row.get::<_, String>(at)?)?;
    let Value::Object(object) = value else {
        bail!("a record that is no JSON object");
    };
    Ok(object)
}
