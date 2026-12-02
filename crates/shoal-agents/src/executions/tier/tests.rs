use super::*;

fn tier(kind: ExecutionKind, agent: bool, publish: bool) -> Tier {
    Runs {
        kind,
        agent,
        publish,
    }
    .tier()
}

#[test]
fn shoals_own_git_operations_run_as_the_daemon() {
    assert_eq!(tier(ExecutionKind::Merge, false, false), Tier::Daemon);
    assert_eq!(tier(ExecutionKind::Unmerge, false, false), Tier::Daemon);
    assert_eq!(tier(ExecutionKind::Command, false, true), Tier::Daemon);
}

#[test]
fn an_agent_runs_above_its_work() {
    assert_eq!(tier(ExecutionKind::Command, true, false), Tier::Agent);
    // A CI job, a demo or a `shoal run` command.
    assert_eq!(tier(ExecutionKind::Command, false, false), Tier::Work);
    assert_eq!(tier(ExecutionKind::Setup, false, false), Tier::Work);
}
