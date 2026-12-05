use super::*;
use anyhow::Result;
use rusqlite::Connection;

use crate::schema::migrate;
use crate::test_support::schemas::generated::{Contents, contents, rows};

pub(super) use crate::test_support::schemas::at_floor;

crate::schema_tests!(CORE);

/// Bring `db` to every schema of core, as the store opens it.
fn migrate(db: &mut Connection) -> Result<()> {
    migrate::migrate(db, &[&CORE])
}

/// Apply the migrations of `db` up to the version `target`, without what
/// their triggers call.
fn migrate_until(db: &mut Connection, target: i64) -> Result<()> {
    migrate::migrate_until(db, &CORE, target)
}

/// A database of [`FLOOR_RELEASE`](crate::schema::FLOOR_RELEASE) that has
/// taken every migration.
fn migrated() -> Result<Connection> {
    let mut db = at_floor()?;
    migrate(&mut db)?;
    Ok(db)
}

/// Apply the migrations of `db` up to `version` with triggers that journal
/// nothing, as [`migrate`] applies them all: the journal reads the tables
/// in this build's shapes, which an earlier version's rows lack.
fn migrate_to(db: &mut Connection, version: i64) -> Result<()> {
    crate::journal::register_quiet(db)?;
    migrate_until(db, version)
}

/// The record of each event the journal keeps, oldest first, as JSON.
fn journal_records(db: &Connection) -> Result<Vec<serde_json::Value>> {
    let all = crate::log::Query {
        class: Some(crate::log::EntryClass::Journal),
        ..crate::log::Query::after(crate::log::Sequence::START, u32::MAX)
    };
    (crate::log::entries(db, &all)?.into_iter())
        .filter_map(|entry| entry.body)
        .map(|body| body.json())
        .collect()
}

#[test]
fn a_migration_s_writes_journal_nothing_whatever_shape_the_tables_had() -> Result<()> {
    let mut db = at_floor()?;
    migrate_to(&mut db, 370)?;
    // Migration 371 deletes this orphan, which fires a trigger that
    // journals; the journal reads columns version 370 lacks.
    db.execute(
        "INSERT INTO space_parents(space_id,parent_id) VALUES ('gone','other')",
        [],
    )?;
    migrate(&mut db)?;
    assert_eq!(journal_records(&db)?, Vec::<serde_json::Value>::new());
    Ok(())
}

/// Everything `db` holds.
fn everything(db: &Connection) -> Result<(Contents, i64)> {
    let version = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok((contents(db, |_| true)?, version))
}

/// How `db` keeps the pages its deletions free: 2 is incremental.
fn auto_vacuum(db: &Connection) -> Result<i64> {
    Ok(db.query_row("PRAGMA auto_vacuum", [], |row| row.get(0))?)
}

#[test]
fn migrated_and_new_databases_keep_freed_pages_for_incremental_vacuum() -> Result<()> {
    let older = at_floor()?;
    assert_eq!(auto_vacuum(&older)?, 0);
    assert_eq!(auto_vacuum(&migrated()?)?, 2);
    assert_eq!(auto_vacuum(&crate::test_support::migrated()?)?, 2);
    Ok(())
}

#[test]
fn a_database_older_than_the_floor_is_refused_without_changes() -> Result<()> {
    let mut older = at_floor()?;
    older.pragma_update(None, "user_version", CORE.floor.version() - 1)?;
    let mut unversioned = at_floor()?;
    unversioned.pragma_update(None, "user_version", 0)?;
    for db in [&mut older, &mut unversioned] {
        let before = everything(db)?;
        let error = migrate(db).unwrap_err();
        let error = format!("{error:#}");
        assert!(error.contains(crate::schema::FLOOR_RELEASE), "{error}");
        assert!(everything(db)? == before);
    }
    Ok(())
}

#[test]
fn a_database_newer_than_this_version_is_refused_without_changes() -> Result<()> {
    let mut db = migrated()?;
    db.execute(
        "UPDATE schema_versions SET version=version+1 WHERE name='core'",
        [],
    )?;
    let before = everything(&db)?;
    assert!(migrate(&mut db).is_err());
    assert!(everything(&db)? == before);
    Ok(())
}

#[test]
fn a_database_with_a_schema_this_version_lacks_is_refused_without_changes() -> Result<()> {
    let mut db = migrated()?;
    db.execute(
        "INSERT INTO schema_versions(name,version) VALUES ('later',1)",
        [],
    )?;
    let before = everything(&db)?;
    let error = format!("{:#}", migrate(&mut db).unwrap_err());
    assert!(error.contains("later"), "{error}");
    assert!(everything(&db)? == before);
    Ok(())
}

#[test]
fn the_floor_s_version_moves_into_the_table_of_versions() -> Result<()> {
    let db = migrated()?;
    let recorded = crate::schema::versions::recorded(&db)?;
    assert_eq!(
        recorded.into_iter().collect::<Vec<_>>(),
        [("core".to_owned(), CORE.version)]
    );
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    assert_eq!(version, 0);
    Ok(())
}

/// A schema whose tables core's migrations made, as the hub's were.
static HANDED: crate::Schema = crate::Schema {
    name: "handed",
    package: "crates/shoal-store",
    version: 1,
    floor: crate::schema::Floor::InCore,
    migrations: &[],
    rebuilds: &[],
    generated: "",
    handed_over: &[],
    kinds: &[],
    table_references: &[],
};

#[test]
fn core_s_latest_version_in_user_version_survives_another_schema_s_start() -> Result<()> {
    // A database the release before schema_versions wrote at core's latest
    // version, so no core migration runs to move it.
    let mut db = migrated()?;
    db.execute_batch("DROP TABLE schema_versions")?;
    db.pragma_update(None, "user_version", CORE.version)?;
    let schemas = [&CORE, &HANDED];
    migrate::migrate(&mut db, &schemas)?;
    migrate::migrate(&mut db, &schemas)?;
    let recorded = crate::schema::versions::recorded(&db)?;
    assert_eq!(
        recorded.into_iter().collect::<Vec<_>>(),
        [("core".to_owned(), CORE.version), ("handed".to_owned(), 1)]
    );
    Ok(())
}

#[test]
fn a_failed_migration_rolls_back_every_step_of_its_batch() -> Result<()> {
    let mut db = at_floor()?;
    // A migration creates this table.
    db.execute_batch("CREATE TABLE run_usage (id INTEGER PRIMARY KEY);")?;
    let before = everything(&db)?;
    assert!(migrate(&mut db).is_err());
    assert!(everything(&db)? == before);
    Ok(())
}

#[test]
fn reviews_keep_their_ids_and_reopens_once_they_can_fail_unsubmitted() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
        BEGIN;
        INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
            VALUES ('workspace','/work','worker','ready','abc','/admin');
        INSERT INTO spaces(id,kind,repository_id,name)
            VALUES ('workspace','workspace','repo','worker');
        COMMIT;
        INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener,holder_id)
            VALUES (1,'workspace',1,1,'review','Still',1,'shoal','workspace');
        INSERT INTO reviews(id,workspace_id,target,opener,agent,state,created_at)
            VALUES (1,'workspace','{\"kind\":\"workspace\"}','shoal','codex','finished',1),
                (2,'workspace','{\"kind\":\"workspace\"}','shoal','codex','cancelled',2);
        INSERT INTO review_reopens(review_id,thread_id) VALUES (1,1);
        DELETE FROM reviews WHERE id=2;",
    )?;
    migrate(&mut db)?;
    let reopened: (i64, i64) = db.query_row(
        "SELECT review_id,thread_id FROM review_reopens",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(reopened, (1, 1));
    db.execute(
        "INSERT INTO reviews(workspace_id,target,opener,agent,state,failure,created_at)
            VALUES ('workspace','{\"kind\":\"workspace\"}','shoal','codex','failed','not-submitted',3)",
        [],
    )?;
    assert_eq!(db.last_insert_rowid(), 3);
    Ok(())
}

#[test]
fn ci_job_runs_move_to_the_runs_as_whole_runs_of_their_job() -> Result<()> {
    let mut db = at_floor()?;
    db.execute_batch(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
        INSERT INTO ci_job_usage(repository_id,workflow,name,ended_at,peak_memory)
            VALUES ('repo','ci.yml','rust (fmt, test)',5,900);",
    )?;
    migrate(&mut db)?;
    let run: (String, String, i64, i64, Option<i64>, bool, bool) = db.query_row(
        "SELECT kind,key,ended_at,peak_memory,duration,whole,oom_killed FROM run_usage",
        [],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        },
    )?;
    let key = r#"["ci.yml","rust (fmt, test)"]"#.to_owned();
    assert_eq!(run, ("ci_job".into(), key, 5, 900, None, true, false));
    Ok(())
}

mod agent_modes;
mod agent_state_narrowing;
mod alert_attachments;
mod alert_marks;
mod alert_number_reuse;
mod alert_places;
mod alert_recipients;
mod approval_columns;
mod approval_deciders;
mod approval_record_fields;
mod branch_change_kinds;
mod checkpoint_columns;
mod claim_states;
mod clean_request_columns;
mod completion_error;
mod conversion_columns;
mod demo_narrowing;
mod execution_records;
mod file_parents;
mod github_activity;
mod hub_member_numbers;
mod hub_numbers;
mod item_activity_states;
mod job_handles;
mod journal_columns;
mod journal_shapes;
mod json_columns;
mod known_machines;
mod lease_acquirers;
mod move_destination_kind;
mod move_operations;
mod moving_spaces;
mod one_space_record;
mod pending_plan_columns;
mod place_origins;
mod post_alert_places;
mod post_alerts;
mod post_files;
mod queue_narrowing;
mod queue_space;
mod queued_plans;
mod removal_directories;
mod removed_space_columns;
mod repository_operations;
mod request_branches;
mod restart_askers;
mod review_openers;
mod review_targets;
mod root_space;
mod run_usage_families;
mod schema;
mod simulator_columns;
mod space_blockers;
mod space_cascades;
mod space_disposable;
mod space_operations;
mod system_space;
mod thread_outcomes;
mod thread_parties;
mod thread_states;
mod turn_retry_narrowing;
mod typed_end_causes;

/// A thread at the floor where the holder offered choices twice, the user
/// picked the second of the first offer, a post on the holder's own side
/// picked one too, and the user resolved it with the first of the second
/// offer.
fn thread_with_picks(db: &Connection) -> Result<()> {
    db.execute_batch(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
        INSERT INTO spaces(id,kind,repository_id,name) VALUES ('chat','chat','repo','asker');
        INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener,
                holder_id,outcome,resolved_by,resolved_at)
            VALUES (1,'chat',1,1,'question','Which database?',1,'user','chat',
                '{\"outcome\":\"answered\",\"choice\":1}','user',9);
        INSERT INTO thread_posts(id,thread_id,created_at,side,sender,sender_id,text,choices,
                recommendation,reason)
            VALUES (1,1,2,'holder','space','chat','Which?','[\"Postgres\",\"SQLite\"]',
                'SQLite','Fewer moving parts');
        INSERT INTO thread_posts(id,thread_id,created_at,side,sender,text,choice)
            VALUES (2,1,3,'opener','user','SQLite',2);
        INSERT INTO thread_posts(id,thread_id,created_at,side,sender,sender_id,text,choice)
            VALUES (3,1,4,'holder','space','chat','Mine',1);
        INSERT INTO thread_posts(id,thread_id,created_at,side,sender,sender_id,text,choices)
            VALUES (4,1,5,'holder','space','chat','And the cache?','[\"Redis\",\"None\"]');",
    )?;
    Ok(())
}

/// The `ui` and `answer` of the post `id`, as JSON.
fn interaction(
    db: &Connection,
    id: i64,
) -> Result<(Option<serde_json::Value>, Option<serde_json::Value>)> {
    let (ui, answer): (Option<String>, Option<String>) = db.query_row(
        "SELECT ui,answer FROM thread_posts WHERE id=?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let parse = |text: Option<String>| text.map(|text| serde_json::from_str(&text)).transpose();
    Ok((parse(ui)?, parse(answer)?))
}

#[test]
fn choices_become_the_surfaces_the_shorthand_builds() -> Result<()> {
    let mut db = at_floor()?;
    thread_with_picks(&db)?;
    migrate(&mut db)?;
    let choices = ["Postgres".to_owned(), "SQLite".to_owned()];
    let built = shoal_protocol::surfaces::Surface::choices(
        &choices,
        Some("SQLite"),
        Some("Fewer moving parts"),
    );
    assert_eq!(interaction(&db, 1)?.0.as_ref(), Some(built.as_json()));
    Ok(())
}

#[test]
fn a_recommendation_without_choices_becomes_a_surface_too() -> Result<()> {
    let mut db = at_floor()?;
    thread_with_picks(&db)?;
    db.execute(
        "INSERT INTO thread_posts(id,thread_id,created_at,side,sender,sender_id,text,
                recommendation,reason)
            VALUES (5,1,6,'holder','space','chat','Port?','8080','Free here')",
        [],
    )?;
    migrate(&mut db)?;
    let built = shoal_protocol::surfaces::Surface::choices(&[], Some("8080"), Some("Free here"));
    assert_eq!(interaction(&db, 5)?.0.as_ref(), Some(built.as_json()));
    Ok(())
}

#[test]
fn picks_become_answers_to_the_other_side_s_choices() -> Result<()> {
    let mut db = at_floor()?;
    thread_with_picks(&db)?;
    migrate(&mut db)?;
    assert_eq!(
        interaction(&db, 2)?.1,
        Some(serde_json::json!({"post": 1, "action": "2"}))
    );
    // Its own side's choices answer nothing.
    assert_eq!(interaction(&db, 3)?, (None, None));
    Ok(())
}

#[test]
fn a_holder_s_resolving_pick_becomes_the_holder_s_answer() -> Result<()> {
    let mut db = at_floor()?;
    // An agent asks the user, who holds the thread and resolves it.
    db.execute_batch(
        "INSERT INTO repositories(id,path,source,last_used) VALUES ('repo','/repo','/repo',1);
        INSERT INTO spaces(id,kind,repository_id,name) VALUES ('agent','chat','repo','asker');
        INSERT INTO threads(id,space_id,space_number,number,kind,name,created_at,opener,
                opener_id,outcome,resolved_by,resolved_at)
            VALUES (1,'agent',1,1,'question','Which database?',1,'space','agent',
                '{\"outcome\":\"answered\",\"choice\":2}','user',9);
        INSERT INTO thread_posts(id,thread_id,created_at,side,sender,sender_id,text,choices)
            VALUES (1,1,2,'opener','space','agent','Which?','[\"Postgres\",\"SQLite\"]');",
    )?;
    migrate(&mut db)?;
    let (id, side, sender, text): (i64, String, String, String) = db.query_row(
        "SELECT id,side,sender,text FROM thread_posts ORDER BY id DESC LIMIT 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    assert_eq!(
        (side.as_str(), sender.as_str(), text.as_str()),
        ("holder", "user", "SQLite")
    );
    assert_eq!(
        interaction(&db, id)?.1,
        Some(serde_json::json!({"post": 1, "action": "2"}))
    );
    Ok(())
}

#[test]
fn a_resolving_pick_answers_the_latest_choices_of_either_side() -> Result<()> {
    let mut db = at_floor()?;
    thread_with_picks(&db)?;
    // The opener offers choices after the holder's, and resolves with 2.
    db.execute_batch(
        "INSERT INTO thread_posts(id,thread_id,created_at,side,sender,text,choices)
            VALUES (5,1,6,'opener','user','Or the queue?','[\"Kafka\",\"NATS\"]');
        UPDATE threads SET outcome='{\"outcome\":\"answered\",\"choice\":2}' WHERE id=1;",
    )?;
    migrate(&mut db)?;
    let (id, text): (i64, String) = db.query_row(
        "SELECT id,text FROM thread_posts ORDER BY id DESC LIMIT 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(text, "NATS");
    assert_eq!(
        interaction(&db, id)?.1,
        Some(serde_json::json!({"post": 5, "action": "2"}))
    );
    Ok(())
}

#[test]
fn the_hub_s_requests_and_summaries_take_the_new_shape_too() -> Result<()> {
    let mut db = at_floor()?;
    let summary = serde_json::json!({"id": "w1", "number": 1, "threads": [{
        "posts": [
            {"id": 1, "side": "holder", "text": "Which?", "choices": ["A", "B"]},
            {"id": 2, "side": "opener", "text": "B", "choice": 2},
        ],
        "resolution": {"outcome": {"outcome": "answered", "choice": 2}},
    }]});
    let queued = serde_json::json!({"post": {"text": "", "choice": 2}});
    db.execute_batch(&format!(
        "INSERT INTO hub_members(id,kind,name,public_key,joined_at)
            VALUES ('laptop','machine','laptop','key',1);
        INSERT INTO hub_spaces(space_id,member_id,summary,reported_at)
            VALUES ('w1','laptop','{summary}',1);
        INSERT INTO hub_queue(member_id,sender_id,call,summary,queued_at,expires_at)
            VALUES ('laptop','desk','{queued}','send',1,2);
        INSERT INTO hub_outbox(call,queued_at) VALUES ('{queued}',1);"
    ))?;
    migrate_until(&mut db, 301)?;
    let read = |sql: &str| -> Result<serde_json::Value> {
        let text: String = db.query_row(sql, [], |row| row.get(0))?;
        Ok(serde_json::from_str(&text)?)
    };
    let summary = read("SELECT summary FROM hub_spaces")?;
    let thread = &summary["threads"][0];
    let built = shoal_protocol::surfaces::Surface::choices(&["A".into(), "B".into()], None, None);
    assert_eq!(&thread["posts"][0]["ui"], built.as_json());
    assert_eq!(thread["posts"][0].get("choices"), None);
    assert_eq!(
        thread["posts"][1]["answer"],
        serde_json::json!({"post": 1, "action": "2"})
    );
    assert_eq!(
        thread["resolution"]["outcome"],
        serde_json::json!({"outcome": "answered"})
    );
    let answer = serde_json::json!({"post": {"text": "", "answer": {"action": "2"}}});
    assert_eq!(read("SELECT call FROM hub_queue")?, answer);
    assert_eq!(read("SELECT call FROM hub_outbox")?, answer);
    Ok(())
}

#[test]
fn the_hub_s_kept_placement_requests_become_lasting_work() -> Result<()> {
    let mut db = at_floor()?;
    let start =
        serde_json::json!({"agent": "claude", "mode": "worker", "heavy": true, "caller": ""});
    db.execute_batch(&format!(
        "INSERT INTO hub_members(id,kind,name,public_key,joined_at)
            VALUES ('laptop','machine','laptop','key',1);
        INSERT INTO hub_packages(space_id,member_id,built_at,size,kept_at,start)
            VALUES ('w1','laptop',1,1,1,'{start}'), ('w2','laptop',1,1,1,NULL);"
    ))?;
    migrate_until(&mut db, 308)?;
    let start_of = |id: &str| -> Result<Option<serde_json::Value>> {
        let sql = "SELECT start FROM hub_packages WHERE space_id=?1";
        let text: Option<String> = db.query_row(sql, [id], |row| row.get(0))?;
        Ok(text.map(|text| serde_json::from_str(&text)).transpose()?)
    };
    let mut lasting = start;
    lasting["lifetime"] = "lasting".into();
    assert_eq!(start_of("w1")?, Some(lasting));
    assert_eq!(start_of("w2")?, None);
    Ok(())
}

#[test]
fn a_resolution_s_pick_becomes_the_opener_s_answer_before_it() -> Result<()> {
    let mut db = at_floor()?;
    thread_with_picks(&db)?;
    let before: i64 = db.query_row("SELECT COUNT(*) FROM space_events", [], |row| row.get(0))?;
    migrate(&mut db)?;
    let (id, side, sender, text, created_at): (i64, String, String, String, i64) = db.query_row(
        "SELECT id,side,sender,text,created_at FROM thread_posts ORDER BY id DESC LIMIT 1",
        [],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        },
    )?;
    assert_eq!(
        (side.as_str(), sender.as_str(), text.as_str(), created_at),
        ("opener", "user", "Redis", 9)
    );
    assert_eq!(
        interaction(&db, id)?.1,
        Some(serde_json::json!({"post": 4, "action": "1"}))
    );
    let outcome: String =
        db.query_row("SELECT outcome FROM thread_states", [], |row| row.get(0))?;
    assert_eq!(outcome, "answered");
    assert_eq!(journal_records(&db)?.len() as i64, before);
    Ok(())
}
