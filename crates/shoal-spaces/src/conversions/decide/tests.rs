use super::*;

/// A space whose workspace has yet to get past its setup.
const UNTOUCHED: Observed = Observed { past_setup: false };
/// A space whose workspace got past its setup.
const SET_UP: Observed = Observed { past_setup: true };
use crate::conversions::pending::tests::{to_agent, to_chat, to_workspace};

use HandoffState::{HandingOff, Waiting};
use ToWorkspaceState::{Creating, HandingOver, Prepared, Preparing, Undoing};

fn workspace(preparation: Option<&str>) -> Pending {
    Pending::Workspace(ToWorkspace {
        preparation: preparation.map(str::to_owned),
        ..to_workspace()
    })
}

/// The workspace record of `decision`, which must have changed it.
fn changed_workspace(decision: &Decision) -> &ToWorkspace {
    match &decision.record {
        Some(Pending::Workspace(to)) => to,
        other => panic!("expected a changed workspace record: {other:?}"),
    }
}

#[test]
fn a_started_preparation_is_recorded_as_the_one_the_agent_waits_for() {
    let decision = decide(
        &Step::ToWorkspace(Creating),
        &workspace(None),
        &Event::PreparationStarted("op"),
        UNTOUCHED,
    );
    assert_eq!(decision.next, Next::Move(Step::ToWorkspace(Preparing)));
    assert_eq!(
        changed_workspace(&decision).preparation.as_deref(),
        Some("op")
    );
}

#[test]
fn a_preparation_s_end_records_it_with_its_hook_failure() {
    for state in [Creating, Preparing] {
        let ended = Event::PreparationEnded {
            operation: "op",
            set_up: true,
            hook_failure: Some("hook exited 1"),
        };
        let decision = decide(
            &Step::ToWorkspace(state),
            &workspace(None),
            &ended,
            UNTOUCHED,
        );
        assert_eq!(decision.next, Next::Move(Step::ToWorkspace(Prepared)));
        let to = changed_workspace(&decision);
        assert_eq!(to.preparation.as_deref(), Some("op"));
        assert_eq!(to.hook_failure.as_deref(), Some("hook exited 1"));
    }
}

#[test]
fn the_end_of_another_preparation_changes_nothing() {
    let ended = Event::PreparationEnded {
        operation: "other",
        set_up: true,
        hook_failure: None,
    };
    let decision = decide(
        &Step::ToWorkspace(Preparing),
        &workspace(Some("op")),
        &ended,
        UNTOUCHED,
    );
    assert_eq!(decision.next, Next::Stay);
    assert!(decision.record.is_none());
}

#[test]
fn a_cancel_before_the_hand_over_gives_the_chat_back() {
    for state in [Creating, Preparing, Prepared] {
        let decision = decide(
            &Step::ToWorkspace(state),
            &workspace(None),
            &Event::Cancel,
            UNTOUCHED,
        );
        assert_eq!(
            decision.next,
            Next::Move(Step::ToWorkspace(Undoing)),
            "{state}"
        );
        assert_eq!(decision.effect, Some(Effect::GiveChatBack), "{state}");
    }
}

#[test]
fn a_worktree_that_failed_gives_the_chat_back() {
    let failed = decide(
        &Step::ToWorkspace(Creating),
        &workspace(None),
        &Event::WorktreeFailed,
        UNTOUCHED,
    );
    assert_eq!(failed.next, Next::Move(Step::ToWorkspace(Undoing)));
    assert_eq!(failed.effect, Some(Effect::GiveChatBack));
}

#[test]
fn a_cancel_after_the_hand_over_began_lets_it_finish() {
    let decision = decide(
        &Step::ToWorkspace(HandingOver),
        &workspace(Some("op")),
        &Event::Cancel,
        UNTOUCHED,
    );
    assert_eq!(decision.next, Next::Stay);
    assert_eq!(decision.effect, None);
}

#[test]
fn a_due_step_hands_over_or_goes_on_giving_the_chat_back() {
    for state in [Creating, Preparing, Prepared, HandingOver] {
        let decision = decide(
            &Step::ToWorkspace(state),
            &workspace(None),
            &Event::Proceed,
            UNTOUCHED,
        );
        assert_eq!(decision.next, Next::Move(Step::ToWorkspace(HandingOver)));
        assert_eq!(decision.effect, Some(Effect::HandOver));
    }
    let undoing = decide(
        &Step::ToWorkspace(Undoing),
        &workspace(None),
        &Event::Proceed,
        UNTOUCHED,
    );
    assert_eq!(undoing.next, Next::Move(Step::ToWorkspace(Undoing)));
    assert_eq!(undoing.effect, Some(Effect::GiveChatBack));
}

#[test]
fn a_cancel_while_waiting_forgets_a_conversion_into_a_chat_or_an_agent_tool() {
    let chat = decide(
        &Step::ToChat(Waiting),
        &Pending::Chat(to_chat()),
        &Event::Cancel,
        UNTOUCHED,
    );
    assert_eq!(chat.next, Next::Finish);
    let agent = Pending::Agent(to_agent());
    let switch = decide(&Step::ToAgent(Waiting), &agent, &Event::Cancel, UNTOUCHED);
    assert_eq!(switch.next, Next::Finish);
}

#[test]
fn a_cancel_once_the_hand_off_began_lets_it_finish() {
    let chat = Pending::Chat(to_chat());
    let decision = decide(&Step::ToChat(HandingOff), &chat, &Event::Cancel, UNTOUCHED);
    assert_eq!(decision.next, Next::Stay);
}

#[test]
fn a_hold_keeps_the_agent_that_carries_on_stopped() {
    let held = decide(
        &Step::ToAgent(Waiting),
        &Pending::Agent(to_agent()),
        &Event::Held,
        UNTOUCHED,
    );
    assert_eq!(held.next, Next::Stay);
    let record = held.record.expect("a held record");
    assert!(!record.restarts_agent());
}

#[test]
fn a_due_conversion_into_a_chat_hands_off() {
    let decision = decide(
        &Step::ToChat(Waiting),
        &Pending::Chat(to_chat()),
        &Event::Proceed,
        UNTOUCHED,
    );
    assert_eq!(decision.next, Next::Move(Step::ToChat(HandingOff)));
    assert_eq!(decision.effect, Some(Effect::HandOver));
}

#[test]
fn a_cancel_once_the_workspace_got_past_its_setup_lets_the_conversion_go_on() {
    for state in [Creating, Preparing, Prepared] {
        let decision = decide(
            &Step::ToWorkspace(state),
            &workspace(None),
            &Event::Cancel,
            SET_UP,
        );
        assert_eq!(decision.next, Next::Stay, "{state}");
        assert_eq!(decision.effect, None, "{state}");
    }
}

#[test]
fn a_chat_being_given_back_once_the_workspace_got_past_its_setup_is_handed_over() {
    let decision = decide(
        &Step::ToWorkspace(Undoing),
        &workspace(None),
        &Event::Proceed,
        SET_UP,
    );
    assert_eq!(decision.next, Next::Move(Step::ToWorkspace(HandingOver)));
    assert_eq!(decision.effect, Some(Effect::HandOver));
}

#[test]
fn a_cancel_after_the_workspace_once_got_past_its_setup_lets_the_conversion_go_on() {
    let set_up = Pending::Workspace(ToWorkspace {
        past_setup: true,
        ..to_workspace()
    });
    // The workspace failed since, as a retried setup leaves it.
    let decision = decide(
        &Step::ToWorkspace(Prepared),
        &set_up,
        &Event::Cancel,
        UNTOUCHED,
    );
    assert_eq!(decision.next, Next::Stay);
    assert_eq!(decision.effect, None);
}

#[test]
fn a_decision_that_sees_the_workspace_past_its_setup_records_it() {
    let decision = decide(
        &Step::ToWorkspace(Preparing),
        &workspace(Some("op")),
        &Event::Held,
        SET_UP,
    );
    assert!(changed_workspace(&decision).past_setup);
}

#[test]
fn a_preparation_end_that_set_the_workspace_up_records_it() {
    let ended = Event::PreparationEnded {
        operation: "op",
        set_up: true,
        hook_failure: None,
    };
    let decision = decide(
        &Step::ToWorkspace(Preparing),
        &workspace(Some("op")),
        &ended,
        UNTOUCHED,
    );
    assert!(changed_workspace(&decision).past_setup);
}

#[test]
fn a_chat_being_given_back_keeps_how_its_preparation_ended() {
    let ended = Event::PreparationEnded {
        operation: "op",
        set_up: true,
        hook_failure: Some("hook exited 1"),
    };
    let decision = decide(
        &Step::ToWorkspace(Undoing),
        &workspace(Some("op")),
        &ended,
        UNTOUCHED,
    );
    assert_eq!(decision.next, Next::Stay);
    let to = changed_workspace(&decision);
    assert_eq!(to.hook_failure.as_deref(), Some("hook exited 1"));
    assert!(to.past_setup);
}

#[test]
fn a_hand_over_a_stop_began_keeps_how_the_preparation_ended() {
    let ended = Event::PreparationEnded {
        operation: "op",
        set_up: true,
        hook_failure: Some("hook exited 1"),
    };
    let decision = decide(
        &Step::ToWorkspace(HandingOver),
        &workspace(Some("op")),
        &ended,
        UNTOUCHED,
    );
    assert_eq!(decision.next, Next::Stay);
    assert_eq!(
        changed_workspace(&decision).hook_failure.as_deref(),
        Some("hook exited 1")
    );
}
