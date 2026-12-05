use super::*;
use crate::conversions::pending::tests::{to_agent, to_chat, to_workspace};

use HandoffState::{HandingOff, Waiting};
use ToWorkspaceState::{Creating, HandingOver, Prepared, Preparing, Repairing, Undoing};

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

fn ended<'a>(operation: &'a str, hook_failure: Option<&'a str>) -> Event<'a> {
    Event::PreparationEnded {
        operation,
        hook_failure,
    }
}

#[test]
fn a_started_preparation_is_recorded_as_the_one_the_agent_waits_for() {
    let decision = decide(
        &Step::ToWorkspace(Creating),
        &workspace(None),
        &Event::PreparationStarted("op"),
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
        let ended = ended("op", Some("hook exited 1"));
        let decision = decide(&Step::ToWorkspace(state), &workspace(None), &ended);
        assert_eq!(decision.next, Next::Move(Step::ToWorkspace(Prepared)));
        let to = changed_workspace(&decision);
        assert_eq!(to.preparation.as_deref(), Some("op"));
        assert_eq!(to.hook_failure.as_deref(), Some("hook exited 1"));
    }
}

#[test]
fn the_end_of_another_preparation_changes_nothing() {
    let ended = ended("other", None);
    let decision = decide(
        &Step::ToWorkspace(Preparing),
        &workspace(Some("op")),
        &ended,
    );
    assert_eq!(decision.next, Next::Stay);
    assert!(decision.record.is_none());
}

#[test]
fn a_hand_over_a_stop_began_keeps_how_the_preparation_ended() {
    let ended = ended("op", Some("hook exited 1"));
    let decision = decide(
        &Step::ToWorkspace(HandingOver),
        &workspace(Some("op")),
        &ended,
    );
    assert_eq!(decision.next, Next::Stay);
    assert_eq!(
        changed_workspace(&decision).hook_failure.as_deref(),
        Some("hook exited 1")
    );
}

#[test]
fn a_worktree_that_failed_gives_the_chat_back() {
    let failed = decide(
        &Step::ToWorkspace(Creating),
        &workspace(None),
        &Event::WorktreeFailed,
    );
    assert_eq!(failed.next, Next::Move(Step::ToWorkspace(Undoing)));
    assert_eq!(failed.effect, Some(Effect::GiveChatBack));
}

#[test]
fn a_cancel_once_the_worktree_exists_lets_the_conversion_go_on() {
    for state in [Creating, Preparing, Prepared, HandingOver] {
        let decision = decide(&Step::ToWorkspace(state), &workspace(None), &Event::Cancel);
        assert_eq!(decision.next, Next::Stay, "{state}");
        assert_eq!(decision.effect, None, "{state}");
    }
}

#[test]
fn a_due_step_hands_over_or_goes_on_giving_the_chat_back() {
    for state in [Creating, Preparing, Prepared, HandingOver] {
        let decision = decide(&Step::ToWorkspace(state), &workspace(None), &Event::Proceed);
        assert_eq!(decision.next, Next::Move(Step::ToWorkspace(HandingOver)));
        assert_eq!(decision.effect, Some(Effect::HandOver));
    }
    let undoing = decide(
        &Step::ToWorkspace(Undoing),
        &workspace(None),
        &Event::Proceed,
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
    );
    assert_eq!(chat.next, Next::Finish);
    let agent = Pending::Agent(to_agent());
    let switch = decide(&Step::ToAgent(Waiting), &agent, &Event::Cancel);
    assert_eq!(switch.next, Next::Finish);
}

#[test]
fn a_cancel_once_the_hand_off_began_lets_it_finish() {
    let chat = Pending::Chat(to_chat());
    let decision = decide(&Step::ToChat(HandingOff), &chat, &Event::Cancel);
    assert_eq!(decision.next, Next::Stay);
}

#[test]
fn a_hold_keeps_the_agent_that_carries_on_stopped() {
    let held = decide(
        &Step::ToAgent(Waiting),
        &Pending::Agent(to_agent()),
        &Event::Held,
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
    );
    assert_eq!(decision.next, Next::Move(Step::ToChat(HandingOff)));
    assert_eq!(decision.effect, Some(Effect::HandOver));
}

#[test]
fn a_chat_that_could_not_be_given_back_waits_for_its_workspace_s_repair() {
    let decision = decide(
        &Step::ToWorkspace(Undoing),
        &workspace(None),
        &Event::UndoFailed,
    );
    assert_eq!(decision.next, Next::Move(Step::ToWorkspace(Repairing)));
    assert_eq!(decision.effect, None);
}

#[test]
fn a_retried_preparation_takes_over_from_an_undo() {
    let decision = decide(
        &Step::ToWorkspace(Undoing),
        &workspace(None),
        &Event::PreparationRetried,
    );
    assert_eq!(decision.next, Next::Move(Step::ToWorkspace(Repairing)));
    assert_eq!(decision.effect, None);
}

#[test]
fn an_undo_holds_its_workspace_only_while_it_stands_and_nothing_else_runs() {
    let undoing = Some(Step::ToWorkspace(Undoing));
    assert_eq!(give_back(undoing, Vec::new()), GiveBack::Hold);
    let running = vec!["setup".to_owned()];
    assert_eq!(give_back(undoing, running.clone()), GiveBack::Busy(running));
}

#[test]
fn an_undo_a_retry_took_over_from_holds_nothing() {
    let creating = Some(Step::ToWorkspace(Creating));
    assert_eq!(give_back(creating, Vec::new()), GiveBack::TakenOver);
    assert_eq!(give_back(None, Vec::new()), GiveBack::TakenOver);
}

#[test]
fn a_conversion_waiting_for_its_repair_never_turns_back() {
    for event in [Event::WorktreeFailed, Event::Cancel] {
        let decision = decide(&Step::ToWorkspace(Repairing), &workspace(None), &event);
        assert_eq!(decision.next, Next::Stay, "{event:?}");
        assert_eq!(decision.effect, None, "{event:?}");
    }
    let due = decide(
        &Step::ToWorkspace(Repairing),
        &workspace(None),
        &Event::Proceed,
    );
    assert_eq!(due.next, Next::Move(Step::ToWorkspace(HandingOver)));
}

#[test]
fn a_stop_holds_a_workspace_s_conversion_in_any_step() {
    for state in [
        Creating,
        Preparing,
        Prepared,
        HandingOver,
        Undoing,
        Repairing,
    ] {
        let decision = decide(&Step::ToWorkspace(state), &workspace(None), &Event::Held);
        assert_eq!(decision.next, Next::Stay);
        assert!(changed_workspace(&decision).held, "{state:?}");
    }
}
