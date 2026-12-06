//! Rules the saved-work decision keeps for every space's saved work.
use std::collections::HashSet;

use proptest::{collection::hash_set, prelude::*, test_runner::TestRunner};
use shoal_core::test_support::properties::config;
use shoal_ids::execution_ids::ExecutionId;

use super::super::saved_reason;
use crate::execution::recovery::{Saved, SavedCommand, SavedSession};
use crate::model::CleanupReason;

/// A space's saved work, the executions left out of it and those whose
/// restores are underway, all drawn from a few executions so that they
/// overlap.
#[derive(Debug, Clone)]
struct Case {
    saved: Saved,
    excepted: HashSet<ExecutionId>,
    underway: HashSet<ExecutionId>,
}

fn executions() -> impl Strategy<Value = HashSet<ExecutionId>> {
    hash_set(
        (0..6u8).prop_map(|n| ExecutionId::from(format!("e{n}"))),
        0..4,
    )
}

fn session(id: ExecutionId) -> SavedSession {
    SavedSession {
        id,
        agent: None,
        stopped_at: None,
        cause: None,
        idle: false,
        waits_in_wrapper: false,
        origin: None,
    }
}

fn case() -> impl Strategy<Value = Case> {
    let lists = (executions(), executions(), executions());
    (lists, executions(), executions()).prop_map(
        |((agents, sessions, commands), excepted, underway)| Case {
            saved: Saved {
                agents: agents.into_iter().map(session).collect(),
                sessions: sessions.into_iter().map(session).collect(),
                commands: (commands.into_iter())
                    .map(|id| SavedCommand {
                        id,
                        argv: Vec::new(),
                    })
                    .collect(),
            },
            excepted,
            underway,
        },
    )
}

fn reason(case: &Case) -> Option<CleanupReason> {
    let excepted = |execution: &ExecutionId| case.excepted.contains(execution);
    saved_reason(&case.saved, excepted, &case.underway)
}

/// The stopped agents and commands the case does not leave out.
fn pending(case: &Case) -> HashSet<ExecutionId> {
    let agents = case.saved.agents.iter().map(|agent| &agent.id);
    let commands = case.saved.commands.iter().map(|command| &command.id);
    (agents.chain(commands))
        .filter(|execution| !case.excepted.contains(*execution))
        .cloned()
        .collect()
}

#[test]
fn last_sessions_and_excepted_work_never_change_the_reason() {
    TestRunner::new(config())
        .run(&case(), |case| {
            let pending = pending(&case);
            let only_pending = Case {
                saved: Saved {
                    agents: (case.saved.agents.iter())
                        .filter(|agent| pending.contains(&agent.id))
                        .cloned()
                        .collect(),
                    sessions: Vec::new(),
                    commands: (case.saved.commands.iter())
                        .filter(|command| pending.contains(&command.id))
                        .cloned()
                        .collect(),
                },
                excepted: HashSet::new(),
                underway: case.underway.clone(),
            };
            prop_assert_eq!(reason(&case), reason(&only_pending));
            Ok(())
        })
        .unwrap();
}

#[test]
fn restores_of_work_the_space_does_not_keep_never_change_the_reason() {
    TestRunner::new(config())
        .run(&case(), |case| {
            let pending = pending(&case);
            let ours = Case {
                underway: case.underway.intersection(&pending).cloned().collect(),
                ..case.clone()
            };
            prop_assert_eq!(reason(&case), reason(&ours));
            Ok(())
        })
        .unwrap();
}

#[test]
fn pending_work_recovers_once_one_of_its_restores_is_underway() {
    TestRunner::new(config())
        .run(&case(), |case| {
            let Some(execution) = pending(&case).into_iter().next() else {
                prop_assert_eq!(reason(&case), None);
                return Ok(());
            };
            let mut restoring = case.clone();
            restoring.underway.insert(execution);
            prop_assert_eq!(reason(&restoring), Some(CleanupReason::Recovering));
            Ok(())
        })
        .unwrap();
}
