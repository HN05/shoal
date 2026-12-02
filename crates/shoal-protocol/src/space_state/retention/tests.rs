use super::*;
use crate::space_state::{AgentRecords, ClaimRecords, CompletedAncestor, HeldLeases};
use crate::state::ExecutionState;

fn claims(snapshot: &SpaceSnapshot) -> Vec<Claim> {
    Claim::of(snapshot, &AgentStage::of(&snapshot.agent))
}

#[test]
fn nothing_recorded_keeps_nothing() {
    assert_eq!(claims(&SpaceSnapshot::chat()), Vec::new());
}

#[test]
fn claims_come_in_the_order_cleanup_checks_them() {
    let snapshot = SpaceSnapshot {
        agent: AgentRecords {
            executions: vec![ExecutionState::Running],
            recovery: true,
            ..AgentRecords::default()
        },
        completion: Some(crate::test_support::completion()),
        claims: ClaimRecords {
            task: true,
            held: true,
            waiting_thread: true,
            pr_proposal: true,
            push_request: true,
            chat_running: true,
            chat_recovery: false,
            converting: true,
            merge_runs: true,
            queued_launch: true,
            completed_ancestor: Some(CompletedAncestor {
                id: SpaceId::generate(),
                name: "lead".parse().unwrap(),
            }),
            pr_watch: true,
            issue: true,
            above: Vec::new(),
            running_commands: true,
            leases: HeldLeases {
                permits: true,
                simulators: true,
                containers: true,
            },
        },
        ..SpaceSnapshot::workspace(crate::state::WorkspaceState::Ready)
    };
    let kinds: Vec<String> = (claims(&snapshot).iter())
        .map(|claim| serde_json::to_value(claim).unwrap()["claim"].to_string())
        .map(|kind| kind.trim_matches('"').to_owned())
        .collect();
    assert_eq!(
        kinds,
        [
            "task",
            "held",
            "waiting_thread",
            "pr_proposal",
            "push_request",
            "chat_running",
            "converting",
            "merge_runs",
            "queued_agent",
            "agent_running",
            "agent_saved",
            "ancestor_completed",
            "pr_watch",
            "completed",
            "issue",
            "running_commands",
            "permits",
            "simulators",
            "containers",
        ]
    );
}

#[test]
fn an_agent_that_has_yet_to_reattach_still_runs() {
    let snapshot = SpaceSnapshot {
        agent: AgentRecords {
            executions: vec![ExecutionState::Unknown],
            ..AgentRecords::default()
        },
        ..SpaceSnapshot::chat()
    };
    assert_eq!(claims(&snapshot), [Claim::AgentRunning]);
}

#[test]
fn a_last_session_keeps_nothing() {
    let snapshot = SpaceSnapshot {
        agent: AgentRecords {
            last_session: true,
            ..AgentRecords::default()
        },
        ..SpaceSnapshot::chat()
    };
    assert_eq!(claims(&snapshot), Vec::new());
}

#[test]
fn a_chat_saved_in_the_worktree_keeps_the_workspace() {
    let snapshot = SpaceSnapshot {
        claims: ClaimRecords {
            chat_recovery: true,
            ..ClaimRecords::default()
        },
        ..SpaceSnapshot::workspace(crate::state::WorkspaceState::Ready)
    };
    assert_eq!(claims(&snapshot), [Claim::AgentSaved]);
}

fn running() -> AgentRecords {
    AgentRecords {
        executions: vec![ExecutionState::Running],
        ..AgentRecords::default()
    }
}

#[test]
fn the_nearest_agent_above_that_runs_keeps_a_space_without_its_own() {
    let coordinated = SpaceSnapshot {
        claims: ClaimRecords {
            above: vec![AgentRecords::default(), running()],
            ..ClaimRecords::default()
        },
        ..SpaceSnapshot::chat()
    };
    assert_eq!(claims(&coordinated), [Claim::CoordinatorRunning]);
    let own = SpaceSnapshot {
        agent: AgentRecords {
            last_session: true,
            ..AgentRecords::default()
        },
        ..coordinated
    };
    assert_eq!(claims(&own), Vec::new());
}

#[test]
fn a_stopped_coordinator_keeps_nothing() {
    let stopped = AgentRecords {
        recovery: true,
        ..AgentRecords::default()
    };
    let snapshot = SpaceSnapshot {
        claims: ClaimRecords {
            above: vec![stopped, running()],
            ..ClaimRecords::default()
        },
        ..SpaceSnapshot::chat()
    };
    assert_eq!(claims(&snapshot), Vec::new());
}
