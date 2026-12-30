use super::*;
use crate::conversions::steps::HandoffState;

const READY: Facts = Facts {
    workspace: Some(WorkspaceState::Ready),
    opening: false,
    preparing: false,
};

#[test]
fn a_conversion_into_a_workspace_waits_for_its_worktree_setup_and_turn_in_order() {
    let step = Step::ToWorkspace;
    let preparing = Facts {
        workspace: Some(WorkspaceState::Preparing),
        ..READY
    };
    let hook_follows = Facts {
        opening: true,
        ..READY
    };
    let hook_runs = Facts {
        preparing: true,
        ..READY
    };
    let failed = Facts {
        workspace: Some(WorkspaceState::Failed),
        ..READY
    };
    use ToWorkspaceState::{Creating, HandingOver, Prepared, Preparing, Repairing};

    let waited = [
        waits(step(Creating), preparing),
        waits(step(Creating), hook_follows),
        waits(step(Preparing), preparing),
        waits(step(Preparing), hook_runs),
        waits(step(Repairing), failed),
        waits(step(Prepared), READY),
        waits(step(HandingOver), hook_follows),
        waits(step(HandingOver), READY),
    ];

    assert_eq!(
        waited,
        [
            Some(ConversionWait::Worktree),
            Some(ConversionWait::Worktree),
            Some(ConversionWait::Setup),
            Some(ConversionWait::Setup),
            Some(ConversionWait::Repair),
            Some(ConversionWait::Turn),
            Some(ConversionWait::Setup),
            Some(ConversionWait::Turn),
        ]
    );
}

#[test]
fn a_step_that_repeats_waits_for_nothing() {
    let nothing_ready = Facts {
        workspace: Some(WorkspaceState::Failed),
        opening: true,
        preparing: true,
    };
    let repeats = [
        Step::ToWorkspace(ToWorkspaceState::Undoing),
        Step::ToWorkspace(ToWorkspaceState::Restarting),
        Step::ToAgent(HandoffState::Restarting),
    ];

    for step in repeats {
        assert_eq!(waits(step, nothing_ready), None, "{step:?}");
    }
}

#[test]
fn a_switch_waits_only_for_its_agents_turn() {
    let step = Step::ToAgent(HandoffState::Waiting);
    let chat = Facts {
        workspace: None,
        ..READY
    };

    assert_eq!(waits(step, chat), Some(ConversionWait::Turn));
    assert_eq!(waits(step, READY), Some(ConversionWait::Turn));
}

#[test]
fn a_mode_change_shows_as_one_and_not_as_a_switch_of_tools() {
    let shown = |continues| {
        let mut to = crate::conversions::pending::tests::to_agent();
        to.taking.continues = continues;
        made_of_the_space(&Pending::Agent(to))
    };
    let left = crate::model::chat_mode();

    assert_eq!(shown(Some(Continues::Leaves(left))), ConversionKind::ToMode);
    assert_eq!(shown(None), ConversionKind::ToAgent);
}
