use anyhow::Result;

use super::*;
use crate::test_support::queries::{check_query_growth, populated_database};
use crate::test_support::rows::{check_columns, mapped_rows};
use crate::test_support::{migrated, seeds};

/// Executions' records as their rows keep them, which take every part of
/// their shape.
pub(super) fn executions() -> Vec<StoredExecution> {
    let executions = serde_json::json!([
        {
            "wrapper": {"pid": 123, "birth": "Sat Nov 28 10:00:00 2026"},
            "child": {"pid": 456, "birth": "Sat Nov 28 10:00:01 2026",
                "unique": {"boot": "b1", "id": 9}},
            "group_id": 456,
            "origin": {"host": "herdr", "place": "place-0", "instance": "0:1",
                "data": {"bin_dir": "/usr/bin"}, "group": "session:01a1", "owned": true,
                "nested": {"host": "zmx", "group": "shoal", "place": "chat-b559",
                    "data": {"socket": "/run/zmx"}, "owned": true,
                    "instance": "16435:1795721037", "nested": {"host": "herdr"}}},
            "agent": "claude", "model": "opus", "effort": "high", "mode": "worker",
            "narrowing": {"control_any_space": "propose", "merge": "gate", "push": "propose"},
        },
        {},
        {
            "wrapper": {"pid": 456, "birth": "Sat Nov 28 10:00:01 2026",
                "unique": {"boot": "b1", "id": 9}},
            "child": {"pid": 123, "birth": "Sat Nov 28 10:00:00 2026"},
            "origin": {"host": "rex", "place": "place-1"},
        },
        {"origin": {"host": "zmx", "place": "place-2", "instance": "2:1", "nested": {"host": "rex"}}},
        {"origin": {"host": "tmux", "place": "place-3", "nested": {"host": "tmux"}}},
        {"origin": {"host": "zellij", "place": "place-4", "nested": {"host": "zellij"}}},
        {"origin": {"host": "terminal", "nested": {"host": "terminal"}}},
    ]);
    serde_json::from_value(executions).unwrap()
}

#[test]
fn the_execution_mapper_uses_named_columns() -> Result<()> {
    check_columns(
        &mapped_rows()?,
        "executions",
        EXECUTION_COLUMNS,
        execution,
        serde_json::json!({
            "id": "execution", "space_id": "workspace", "state": "unknown",
            "wrapper": {"pid": 123, "birth": "wrapper"},
            "child": {"pid": 456, "birth": "child"}, "group_id": 456,
            "agent": "claude"
        }),
    )
}

#[test]
fn execution_owner_reads_search_their_index() -> Result<()> {
    let db = populated_database()?;
    check_query_growth(
        &db,
        &executions_query(),
        "executions",
        "space_id",
        "owner-0",
    )
}

#[test]
fn each_execution_is_read_with_its_space() -> Result<()> {
    let mut db = migrated()?;
    let db = crate::test_support::write(&mut db)?;
    let topic = seeds::ready_workspace(&db, "repo", "topic", "topic")?;
    let other = seeds::ready_workspace(&db, "repo", "other", "other")?;
    for (id, space) in [("first", &topic.id), ("second", &other.id)] {
        seeds::bare_execution(&db, id, space, ExecutionState::Running)?;
    }
    let read = execution_spaces(&db)?;
    assert_eq!(
        read,
        [("first".into(), topic.id), ("second".into(), other.id)]
    );
    Ok(())
}
