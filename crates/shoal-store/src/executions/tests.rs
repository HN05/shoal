use anyhow::Result;

use super::*;
use crate::test_support::{migrated, seeds};

/// What executions keep beside their space and state, which takes every
/// part of its shape.
pub(crate) fn details() -> Vec<StoredExecution> {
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
            "worktree_id": "work",
        },
        {"shoal_run":true},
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

/// Executions as their records keep them: each shape of what they keep,
/// in each state, numbered in order.
pub(crate) fn samples() -> Vec<RecordedExecution> {
    let states = [
        ExecutionState::Running,
        ExecutionState::Stopping,
        ExecutionState::Finished,
        ExecutionState::StoppingSurvivors,
        ExecutionState::Verifying,
        ExecutionState::Unknown,
    ];
    let details = details();
    let last = details.len() - 1;
    (details.into_iter().enumerate())
        .map(|(at, details)| {
            // Each runs in the worktree its space works in, but the last, a
            // chat's, which has none.
            let (space_id, worktree_id) = match at == last {
                true => ("chat".into(), None),
                false => ("work".into(), Some("work".into())),
            };
            RecordedExecution {
                id: format!("run-{at}").into(),
                space_id,
                state: states[at % states.len()],
                number: at as i64 + 1,
                details: StoredExecution {
                    worktree_id,
                    ..details
                },
            }
        })
        .collect()
}

#[test]
fn an_execution_names_its_worktree_no_more_once_the_worktree_goes() -> Result<()> {
    let mut db = migrated()?;
    let tx = crate::test_support::write(&mut db)?;
    let topic = seeds::ready_workspace(&tx, "repo", "topic", "topic")?;
    seeds::bare_execution(&tx, "run", &topic.id, ExecutionState::Running)?;
    let worktree = topic.repository.worktree.id.clone();
    let id = ExecutionId::from("run".to_owned());
    let named = get(&tx.state(), &id).map(|run| run.details.worktree_id.clone());
    tx.commit()?;

    let tx = crate::test_support::write(&mut db)?;
    seeds::forget_worktree(&tx, &worktree);
    tx.commit()?;

    assert_eq!(named, Some(Some(worktree)));
    let tx = crate::test_support::write(&mut db)?;
    let execution = get(&tx.state(), &id).map(|run| run.details.worktree_id.clone());
    assert_eq!(execution, Some(None), "the execution stays with its space");
    Ok(())
}

#[test]
fn each_execution_is_read_with_its_space_in_the_order_recorded() -> Result<()> {
    let mut db = migrated()?;
    let db = crate::test_support::write(&mut db)?;
    let topic = seeds::ready_workspace(&db, "repo", "topic", "topic")?;
    let other = seeds::ready_workspace(&db, "repo", "other", "other")?;
    for (id, space) in [
        ("first", &topic.id),
        ("second", &other.id),
        ("third", &topic.id),
    ] {
        seeds::bare_execution(&db, id, space, ExecutionState::Running)?;
    }
    let state = db.state();
    assert_eq!(
        execution_spaces(&state),
        [
            ("first".into(), topic.id.clone()),
            ("second".into(), other.id),
            ("third".into(), topic.id.clone()),
        ]
    );
    let ids: Vec<_> = (of_space(&state, &topic.id).into_iter())
        .map(|execution| execution.id.as_str())
        .collect();
    assert_eq!(ids, ["first", "third"]);
    Ok(())
}
