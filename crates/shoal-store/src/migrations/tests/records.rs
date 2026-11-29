//! The stored records' pins prove the migrations: each pinned column's
//! migration sample holds rows in the shape the column had at the floor, or
//! at the migration that created its table, and the migrations after it
//! must turn them into the column's golden samples.
use std::collections::BTreeSet;
use std::path::Path;

use anyhow::bail;
use rusqlite::functions::FunctionFlags;
use serde_json::Value;

use super::*;
use crate::test_support::records::{Column, marked_columns, records_dir};

/// The columns the schema marks as JSON whose records are not pinned yet,
/// which the crates that write them pin.
const UNPINNED: &[(&str, &str)] = &[
    ("access_requests", "record"),
    ("agent_queue", "env"),
    ("agent_queue", "issue_labels"),
    ("agent_queue", "narrowing"),
    ("agent_queue", "plan"),
    ("agent_queue", "source"),
    ("agent_restarts", "restart"),
    ("alerts", "relayed_files"),
    ("changed_on_both_sides", "files"),
    ("chat_marks", "alert"),
    ("checkpoints", "record"),
    ("executions", "narrowing"),
    ("failed_launches", "env"),
    ("failed_launches", "issue_labels"),
    ("failed_launches", "narrowing"),
    ("failed_launches", "plan"),
    ("failed_launches", "source"),
    ("gate_sessions", "rules"),
    ("hub_known_tree", "tree"),
    ("hub_membership", "connect"),
    ("hub_outbox", "call"),
    ("hub_packages", "start"),
    ("hub_queue", "call"),
    ("hub_repositories", "summary"),
    ("hub_shared_items", "value"),
    ("hub_space_copies", "summary"),
    ("hub_spaces", "summary"),
    ("hub_user_alerts", "alert"),
    ("merge_runs", "runs"),
    ("pending_moves", "move_order"),
    ("pending_updates", "updates"),
    ("pr_activity", "record"),
    ("pr_cleanup", "record"),
    ("removed_spaces", "record"),
    ("repository_agent_environments", "environment"),
    ("reviews", "model"),
    ("reviews", "posted"),
    ("reviews", "target"),
    ("session_cleanup", "origin"),
    ("session_cleanup", "owner"),
    ("shared_items", "value"),
    ("space_changes", "added"),
    ("space_changes", "removed"),
    ("space_completion", "record"),
    ("space_conversions", "record"),
    ("space_files", "attached_by"),
    ("space_files", "session"),
    ("space_item_activity", "record"),
    ("space_moves", "carrying"),
    ("space_moves", "checkpoints"),
    ("space_moves", "destination"),
    ("space_moves", "saved_before"),
    ("space_moves", "unsaved"),
    ("space_progress", "record"),
    ("spaces", "narrowing"),
    ("thread_posts", "answer"),
    ("thread_posts", "ui"),
    ("threads", "outcome_details"),
    ("trigger_runs", "launch"),
    ("waiting_preparations", "env"),
    ("waiting_preparations", "steps"),
    ("waiting_preparations", "waits"),
    ("workspaces", "made_for"),
    ("workspaces", "pending_plan"),
];

/// What the records directory holds of a column.
const SCHEMA_FILE: &str = ".schema.json";
const SAMPLES_FILE: &str = ".samples.json";
const MIGRATION_SAMPLE: &str = ".sql";
/// What begins the line of a migration sample after which its rows wait
/// for a later migration, whose version follows.
const LATER: &str = "-- At migration ";

/// The columns whose file in `dir` ends in `suffix`: none before the first
/// pin.
fn columns_with(dir: &Path, suffix: &str) -> Result<BTreeSet<Column>> {
    let mut columns = BTreeSet::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(columns),
        Err(error) => return Err(error).with_context(|| format!("read {}", dir.display())),
    };
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let Some(column) = name.strip_suffix(suffix) else {
            continue;
        };
        let (table, column) = column
            .split_once('.')
            .with_context(|| format!("{name} names no table.column"))?;
        columns.insert((table.to_owned(), column.to_owned()));
    }
    Ok(columns)
}

fn named(columns: impl IntoIterator<Item = Column>) -> String {
    let names: Vec<_> = (columns.into_iter())
        .map(|(table, column)| format!("{table}.{column}"))
        .collect();
    names.join(", ")
}

#[test]
fn the_marked_pinned_and_sampled_columns_are_one_set() -> Result<()> {
    let dir = records_dir()?;
    let marked = marked_columns()?;
    let pinned = columns_with(&dir, SAMPLES_FILE)?;
    let schemas = columns_with(&dir, SCHEMA_FILE)?;
    let sampled = columns_with(&dir, MIGRATION_SAMPLE)?;
    let unpinned: BTreeSet<Column> = (UNPINNED.iter())
        .map(|&(table, column)| (table.to_owned(), column.to_owned()))
        .collect();
    let problems = [
        (
            "marked as JSON but not pinned",
            marked
                .difference(&pinned)
                .filter(|column| !unpinned.contains(*column))
                .cloned()
                .collect::<Vec<_>>(),
        ),
        (
            "pinned but not marked as JSON",
            pinned.difference(&marked).cloned().collect(),
        ),
        (
            "given samples but no schema",
            pinned.symmetric_difference(&schemas).cloned().collect(),
        ),
        (
            "pinned without a migration sample",
            pinned.difference(&sampled).cloned().collect(),
        ),
        (
            "given a migration sample but not pinned",
            sampled.difference(&pinned).cloned().collect(),
        ),
        (
            "listed in UNPINNED but pinned",
            unpinned.intersection(&pinned).cloned().collect(),
        ),
        (
            "listed in UNPINNED but not marked as JSON",
            unpinned.difference(&marked).cloned().collect(),
        ),
    ];
    let found: Vec<_> = (problems.into_iter())
        .filter(|(_, columns)| !columns.is_empty())
        .map(|(problem, columns)| format!("{problem}: {}", named(columns)))
        .collect();
    assert!(
        found.is_empty(),
        "columns of {}:\n{}",
        dir.display(),
        found.join("\n")
    );
    Ok(())
}

#[test]
fn each_migration_sample_migrates_into_its_columns_golden_samples() -> Result<()> {
    let dir = records_dir()?;
    let columns = columns_with(&dir, MIGRATION_SAMPLE)?;
    let failures: Vec<String> = std::thread::scope(|scope| {
        let checks: Vec<_> = (columns.iter())
            .map(|column| (column, scope.spawn(|| migrated_sample(&dir, column))))
            .collect();
        (checks.into_iter())
            .filter_map(|((table, column), check)| match check.join() {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(format!("{table}.{column}: {error:#}")),
                Err(_) => Some(format!("{table}.{column}: the check panicked")),
            })
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    Ok(())
}

/// Check that the migration sample of `column` in `dir` migrates into its
/// golden samples.
fn migrated_sample(dir: &Path, (table, column): &Column) -> Result<()> {
    let name = format!("{table}.{column}");
    let sample = std::fs::read_to_string(dir.join(format!("{name}{MIGRATION_SAMPLE}")))?;
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(
        dir.join(format!("{name}{SAMPLES_FILE}")),
    )?)?;
    let mut db = holding(table)?;
    for (later, rows) in stages(&sample)? {
        if let Some(later) = later {
            migrate_until(&mut db, later)?;
        }
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        db.execute_batch(&rows)
            .with_context(|| format!("insert the migration sample at version {version}"))?;
    }
    migrate_until(&mut db, SCHEMA_VERSION)?;
    let migrated = sorted(column_values(&db, table, column)?);
    let golden = sorted(golden.as_array().cloned().unwrap_or_default());
    let unmatched: Vec<_> = migrated
        .iter()
        .filter(|row| !golden.contains(row))
        .collect();
    let missing: Vec<_> = golden
        .iter()
        .filter(|sample| !migrated.contains(sample))
        .collect();
    if !unmatched.is_empty() || !missing.is_empty() {
        bail!(
            "the migrated rows differ from the golden samples: a shape change needs a \
             migration that rewrites the old rows, and a new sample a row in the migration \
             sample\nmigrated rows no golden sample matches:\n{}\ngolden samples no row \
             migrated into:\n{}",
            lines(&unmatched),
            lines(&missing)
        );
    }
    Ok(())
}

/// The rows of a migration `sample`, each with the later migration it
/// waits for: a line [`LATER`] and a version begins rows of a shape that
/// migration first allowed.
fn stages(sample: &str) -> Result<Vec<(Option<i64>, String)>> {
    let mut stages = vec![(None, String::new())];
    for line in sample.lines() {
        if let Some(version) = line.strip_prefix(LATER) {
            let digits = version.split(|c: char| !c.is_ascii_digit()).next();
            let version = (digits.unwrap_or_default().parse())
                .with_context(|| format!("{line} names no migration"))?;
            stages.push((Some(version), String::new()));
        } else {
            let rows = &mut stages.last_mut().expect("a first stage").1;
            rows.push_str(line);
            rows.push('\n');
        }
    }
    Ok(stages)
}

/// A database at the first version that has `table`: the floor, or the
/// migration that created it. Its triggers journal nothing, so the sample's
/// rows are all its columns hold.
fn holding(table: &str) -> Result<Connection> {
    let mut db = at_floor()?;
    let ignore = FunctionFlags::SQLITE_UTF8;
    db.create_scalar_function("journal_append", 3, ignore, |_| Ok(rusqlite::types::Null))?;
    db.create_scalar_function("journal_amend_created_base", 2, ignore, |_| {
        Ok(rusqlite::types::Null)
    })?;
    let mut versions = MIGRATIONS.iter().map(|(version, ..)| *version);
    while !crate::exists(
        &db,
        "SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1",
        [table],
    )? {
        let Some(next) = versions.next() else {
            bail!("no migration creates the table {table}");
        };
        migrate_until(&mut db, next)?;
    }
    Ok(db)
}

/// The JSON of each row's `column` that holds a value.
fn column_values(db: &Connection, table: &str, column: &str) -> Result<Vec<Value>> {
    let mut statement = db.prepare(&format!(
        "SELECT \"{column}\" FROM \"{table}\" WHERE \"{column}\" IS NOT NULL"
    ))?;
    let texts = statement.query_map([], |row| row.get::<_, String>(0))?;
    texts
        .map(|text| Ok(serde_json::from_str(&text?)?))
        .collect()
}

fn sorted(mut values: Vec<Value>) -> Vec<Value> {
    values.sort_by_cached_key(Value::to_string);
    values
}

fn lines(values: &[&Value]) -> String {
    match values {
        [] => "  none".to_owned(),
        values => (values.iter())
            .map(|value| format!("  {value}"))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}
