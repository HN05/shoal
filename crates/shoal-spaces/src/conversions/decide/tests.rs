use super::*;
use crate::conversions::pending::tests::{to_agent, to_chat, to_directory, to_workspace};
use shoal_ids::execution_ids::ExecutionId;

use HandoffState::{HandingOff, Waiting};
use ToWorkspaceState::{
    Creating, HandingOver, Prepared, Preparing, Repairing, Restarting, Undoing,
};

fn workspace(preparation: Option<&str>) -> Pending {
    Pending::Workspace(ToWorkspace {
        preparation: preparation.map(str::to_owned),
        ..to_workspace()
    })
}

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
fn a_cancel_while_waiting_forgets_a_conversion_into_a_chat_an_agent_tool_or_a_directory() {
    let chat = decide(
        &Step::ToChat(Waiting),
        &Pending::Chat(to_chat()),
        &Event::Cancel,
    );
    assert_eq!(chat.next, Next::Finish);
    let agent = Pending::Agent(to_agent());
    let switch = decide(&Step::ToAgent(Waiting), &agent, &Event::Cancel);
    assert_eq!(switch.next, Next::Finish);
    let directory = Pending::Directory(to_directory());
    let change = decide(&Step::ToDirectory(Waiting), &directory, &Event::Cancel);
    assert_eq!(change.next, Next::Finish);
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
        Restarting,
    ] {
        let decision = decide(&Step::ToWorkspace(state), &workspace(None), &Event::Held);
        assert_eq!(decision.next, Next::Stay);
        assert!(changed_workspace(&decision).held, "{state:?}");
    }
}

fn restart() -> Restart {
    Restart {
        execution: ExecutionId::generate(),
        origin: None,
    }
}

fn held_workspace(hook_failure: Option<&str>) -> Pending {
    Pending::Workspace(ToWorkspace {
        held: true,
        hook_failure: hook_failure.map(str::to_owned),
        ..to_workspace()
    })
}

#[test]
fn a_hand_over_records_the_restart_that_follows() {
    let restart = restart();
    let handed_over = Event::HandedOver(Some(&restart));
    let decision = decide(
        &Step::ToWorkspace(HandingOver),
        &workspace(None),
        &handed_over,
    );
    assert_eq!(decision.next, Next::Move(Step::ToWorkspace(Restarting)));
    assert_eq!(decision.effect, Some(Effect::Restart));
    assert_eq!(
        changed_workspace(&decision).restart,
        Some(Box::new(restart))
    );
}

#[test]
fn a_hand_over_a_stop_keeps_stopped_ends_the_conversion() {
    let restart = restart();
    let kept = decide(
        &Step::ToWorkspace(HandingOver),
        &workspace(None),
        &Event::HandedOver(None),
    );
    assert_eq!(kept.next, Next::Finish);
    let held = decide(
        &Step::ToWorkspace(HandingOver),
        &held_workspace(None),
        &Event::HandedOver(Some(&restart)),
    );
    assert_eq!(held.next, Next::Finish);
}

#[test]
fn a_held_hand_over_whose_hook_failed_goes_on_to_tell_the_user() {
    let restart = restart();
    let decision = decide(
        &Step::ToWorkspace(HandingOver),
        &held_workspace(Some("hook exited 1")),
        &Event::HandedOver(Some(&restart)),
    );
    assert_eq!(decision.next, Next::Move(Step::ToWorkspace(Restarting)));
}

#[test]
fn a_queued_restore_releases_the_chat_agent_from_a_stop() {
    for (held, restore_queued, expected) in [
        (true, false, Follows::KeepStopped),
        (true, true, Follows::Restart),
        (false, false, Follows::Restart),
        (false, true, Follows::Restart),
    ] {
        let pending = Pending::Chat(ToChat { held, ..to_chat() });
        let decision = decide(
            &Step::ToChat(HandingOff),
            &pending,
            &Event::WorkspaceReplaced { restore_queued },
        );
        let recorded = decision.record.as_ref().unwrap_or(&pending);
        assert_eq!(
            follows(recorded, false),
            expected,
            "held={held} restore_queued={restore_queued}"
        );
        assert_eq!(
            decision.next,
            Next::Move(Step::ToChat(HandoffState::Restarting))
        );
        assert_eq!(decision.effect, Some(Effect::Restart));
    }
}

#[test]
fn a_hand_off_into_a_chat_records_the_agent_that_carries_on() {
    let leaving = crate::spaces::sessions::Leaving {
        agent: "claude".into(),
        session: None,
        execution: ExecutionId::generate(),
        origin: None,
        model: Default::default(),
        untold: None,
        restart: None,
    };
    let decision = decide(
        &Step::ToChat(HandingOff),
        &Pending::Chat(to_chat()),
        &Event::Leaving(Some(&leaving)),
    );
    assert_eq!(decision.next, Next::Stay);
    match decision.record {
        Some(Pending::Chat(to)) => assert_eq!(to.leaving, Some(Box::new(leaving))),
        other => panic!("expected a changed chat record: {other:?}"),
    }
}

#[test]
fn a_switch_records_the_new_tool_s_restart_unless_a_stop_held_it() {
    let restart = restart();
    let handed_over = Event::HandedOver(Some(&restart));
    for state in [Waiting, HandingOff] {
        let decision = decide(
            &Step::ToAgent(state),
            &Pending::Agent(to_agent()),
            &handed_over,
        );
        assert_eq!(
            decision.next,
            Next::Move(Step::ToAgent(HandoffState::Restarting))
        );
        match decision.record {
            Some(Pending::Agent(to)) => assert_eq!(to.restart, Some(Box::new(restart.clone()))),
            other => panic!("expected a changed switch record: {other:?}"),
        }
    }
    let held = Pending::Agent(ToAgent {
        held: true,
        ..to_agent()
    });
    let decision = decide(&Step::ToAgent(HandingOff), &held, &handed_over);
    assert_eq!(decision.next, Next::Finish);
}

#[test]
fn a_directory_change_records_the_agent_s_restart_unless_a_stop_held_it() {
    let restart = restart();
    let handed_over = Event::HandedOver(Some(&restart));
    for state in [Waiting, HandingOff] {
        let decision = decide(
            &Step::ToDirectory(state),
            &Pending::Directory(to_directory()),
            &handed_over,
        );
        assert_eq!(
            decision.next,
            Next::Move(Step::ToDirectory(HandoffState::Restarting))
        );
        match decision.record {
            Some(Pending::Directory(to)) => {
                assert_eq!(to.restart, Some(Box::new(restart.clone())));
            }
            other => panic!("expected a changed directory record: {other:?}"),
        }
    }
    let held = Pending::Directory(ToDirectory {
        held: true,
        ..to_directory()
    });
    let decision = decide(&Step::ToDirectory(HandingOff), &held, &handed_over);
    assert_eq!(decision.next, Next::Finish);
    assert_eq!(follows(&held, false), Follows::KeepStopped);
}

#[test]
fn a_due_directory_change_hands_off_once_its_agent_s_turn_ended() {
    let decision = decide(
        &Step::ToDirectory(Waiting),
        &Pending::Directory(to_directory()),
        &Event::Proceed,
    );
    assert_eq!(decision.next, Next::Move(Step::ToDirectory(HandingOff)));
    assert_eq!(decision.effect, Some(Effect::HandOver));
}

#[test]
fn a_due_restart_repeats_itself_and_never_hands_over_again() {
    let conversions = [
        (Step::ToWorkspace(Restarting), workspace(None)),
        (
            Step::ToChat(HandoffState::Restarting),
            Pending::Chat(to_chat()),
        ),
        (
            Step::ToAgent(HandoffState::Restarting),
            Pending::Agent(to_agent()),
        ),
        (
            Step::ToDirectory(HandoffState::Restarting),
            Pending::Directory(to_directory()),
        ),
    ];
    for (step, pending) in conversions {
        let decision = decide(&step, &pending, &Event::Proceed);
        assert_eq!(decision.next, Next::Move(step), "{step:?}");
        assert_eq!(decision.effect, Some(Effect::Restart), "{step:?}");
        let cancel = decide(&step, &pending, &Event::Cancel);
        assert_eq!(cancel.next, Next::Stay, "{step:?}");
    }
}

#[test]
fn a_restore_that_waits_or_runs_already_starts_nothing_more() {
    for pending in [
        workspace(None),
        held_workspace(Some("hook exited 1")),
        Pending::Chat(to_chat()),
        Pending::Agent(to_agent()),
    ] {
        assert_eq!(follows(&pending, true), Follows::Restarted, "{pending:?}");
    }
}

#[test]
fn a_restart_tells_of_a_failed_hook_or_keeps_a_held_agent_stopped() {
    assert_eq!(follows(&workspace(None), false), Follows::Restart);
    let failed = held_workspace(Some("hook exited 1"));
    assert_eq!(follows(&failed, false), Follows::TellHookFailure);
    assert_eq!(follows(&held_workspace(None), false), Follows::KeepStopped);
    let held_chat = Pending::Chat(ToChat {
        held: true,
        ..to_chat()
    });
    assert_eq!(follows(&held_chat, false), Follows::KeepStopped);
    assert_eq!(
        follows(&Pending::Agent(to_agent()), false),
        Follows::Restart
    );
}
