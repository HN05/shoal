use crate::space_state::{SpaceSnapshot, SpaceState};
use crate::state::WorkspaceState;

use super::*;

fn state() -> SpaceState {
    SpaceState::of(&SpaceSnapshot::workspace(WorkspaceState::Ready))
}

#[test]
fn what_keeps_a_space_from_every_removal_keeps_it_from_both_rules() {
    for rule in [Rule::Idle, Rule::Merged] {
        assert_eq!(
            verdict(&Claim::WaitingThread, rule, &state()),
            Verdict::Keeps(CleanupReason::WaitingThread)
        );
        assert_eq!(
            verdict(&Claim::Permits, rule, &state()),
            Verdict::Keeps(CleanupReason::Permits)
        );
        assert_eq!(
            verdict(&Claim::MergeRuns, rule, &state()),
            Verdict::Keeps(CleanupReason::MergeRuns)
        );
        assert_eq!(
            verdict(&Claim::StackedBase, rule, &state()),
            Verdict::Keeps(CleanupReason::StackedBase)
        );
        assert_eq!(
            verdict(&Claim::AgentRunning, rule, &state()),
            Verdict::Check(LiveCheck::AgentRuns)
        );
    }
}

#[test]
fn merged_cleanup_takes_a_space_whatever_its_agent_s_saved_work_and_assignment() {
    let ancestor = Claim::AncestorCompleted {
        id: "parent".into(),
        name: "parent".into(),
    };
    for claim in [
        Claim::AgentSaved,
        ancestor.clone(),
        Claim::PrWatch,
        Claim::Completed,
        Claim::Issue,
        Claim::CoordinatorRunning,
    ] {
        assert_eq!(verdict(&claim, Rule::Merged, &state()), Verdict::Ignored);
    }
    assert_eq!(
        verdict(&Claim::AgentSaved, Rule::Idle, &state()),
        Verdict::Check(LiveCheck::AgentSaved)
    );
    assert_eq!(
        verdict(&ancestor, Rule::Idle, &state()),
        Verdict::Check(LiveCheck::AncestorCompleted)
    );
    assert_eq!(
        verdict(&Claim::PrWatch, Rule::Idle, &state()),
        Verdict::Check(LiveCheck::PrWatch)
    );
    assert_eq!(
        verdict(&Claim::CoordinatorRunning, Rule::Idle, &state()),
        Verdict::Keeps(CleanupReason::ParentAgentRunning)
    );
}

#[test]
fn a_completion_says_whether_another_branch_has_its_work() {
    let mut snapshot = SpaceSnapshot::workspace(WorkspaceState::Ready);
    let mut completion = crate::test_support::completion();
    completion.integrated = true;
    snapshot.completion = Some(completion);
    assert_eq!(
        verdict(&Claim::Completed, Rule::Idle, &SpaceState::of(&snapshot)),
        Verdict::Keeps(CleanupReason::Completed { integrated: true })
    );
}
