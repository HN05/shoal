use super::*;
use crate::control::ProtectionExt;
use crate::overload::Pressure;

const EXECUTION: &str = "run-1";

fn agent() -> Agent {
    Agent::from("claude")
}

fn waiting() -> SpaceState {
    SpaceState {
        waits: true,
        ..SpaceState::default()
    }
}

fn idle() -> SpaceState {
    SpaceState::default()
}

fn done() -> SpaceState {
    SpaceState {
        done: true,
        ..SpaceState::default()
    }
}

/// The alert of a stop for `protection` that ended `stopped`, restoring
/// as `restore` says, in a space in `state`.
fn stop_alert(
    protection: &Protection,
    stopped: Stopped,
    restore: Restore,
    state: SpaceState,
) -> Option<Alert> {
    let (agent, execution, space) = (agent(), EXECUTION.into(), SpaceSelector::from("7"));
    let stop = Stop {
        agent: &agent,
        execution: &execution,
        space: &space,
        protection,
        stopped,
        restore,
        handoff_saved: true,
    };
    alert(&End::Stop(stop), state)
}

/// The message of the stop alert, which must go.
fn stop_message(
    protection: &Protection,
    stopped: Stopped,
    restore: Restore,
    state: SpaceState,
) -> String {
    let sent = stop_alert(protection, stopped, restore, state).expect("the stop alerts");
    assert_eq!(sent.kind, AlertKind::AgentStopped);
    sent.message
}

#[test]
fn a_stop_names_what_it_ended_by_its_cause_and_turn() {
    let load = Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE).cause();
    let cases = [
        (EndCause::Restart, false, Stopped::Restart),
        (EndCause::Blocked, true, Stopped::Blocked),
        (EndCause::RateLimited, true, Stopped::TurnRetry),
        (EndCause::TurnRetry, true, Stopped::TurnRetry),
        (EndCause::IdleSleep, true, Stopped::BetweenTurns),
        (EndCause::MakingRoom, true, Stopped::BetweenTurns),
        (load.clone(), true, Stopped::BetweenTurns),
        (load, false, Stopped::MidTurn),
    ];
    for (cause, between_turns, stopped) in cases {
        assert_eq!(Stopped::of(&cause, between_turns), stopped, "{cause:?}");
    }
}

#[test]
fn an_idle_stop_of_a_space_that_waits_alerts_no_one() {
    let away = Protection::idle(EndCause::IdleSleep);
    let sent = stop_alert(&away, Stopped::BetweenTurns, Restore::Automatic, waiting());
    assert_eq!(sent, None);
}

#[test]
fn an_idle_stop_with_nothing_to_wait_on_says_so() {
    let away = Protection::idle(EndCause::IdleSleep);
    let message = stop_message(&away, Stopped::BetweenTurns, Restore::Automatic, idle());
    assert!(
        message.contains("nothing that will restore it"),
        "{message}"
    );
    assert!(
        message.contains("shoal resume s7 --execution run-1"),
        "{message}"
    );
}

#[test]
fn an_idle_stop_after_a_restore_that_missed_its_turn_alerts_though_the_space_waits() {
    let away = Protection::idle(EndCause::IdleSleep);
    let missed = SpaceState {
        since_restore: SinceRestore::MissedTurn,
        ..waiting()
    };
    let message = stop_message(&away, Stopped::BetweenTurns, Restore::Automatic, missed);
    assert!(
        message.contains("started no turn since it was restored"),
        "{message}"
    );
    assert!(
        !message.contains("nothing that will restore it"),
        "{message}"
    );
}

#[test]
fn an_idle_stop_after_a_restore_with_nothing_to_do_says_it_took_no_turn_unless_the_space_waits() {
    let away = Protection::idle(EndCause::IdleSleep);
    let idled = |state| SpaceState {
        since_restore: SinceRestore::Idled,
        ..state
    };
    let quiet = stop_alert(
        &away,
        Stopped::BetweenTurns,
        Restore::Automatic,
        idled(waiting()),
    );
    assert_eq!(quiet, None);
    let message = stop_message(
        &away,
        Stopped::BetweenTurns,
        Restore::Automatic,
        idled(idle()),
    );
    assert!(
        message.contains("started no turn since it was restored"),
        "{message}"
    );
    assert!(
        message.contains("nothing that will restore it"),
        "{message}"
    );
}

#[test]
fn an_idle_stop_without_an_automatic_restore_alerts_though_the_space_waits() {
    let away = Protection::idle(EndCause::IdleSleep);
    let message = stop_message(&away, Stopped::BetweenTurns, Restore::Unrecorded, waiting());
    assert!(message.contains("could not be recorded"), "{message}");
}

#[test]
fn a_stop_for_a_turn_retry_alerts_no_one() {
    let retry = Protection::retrying(crate::state::TurnFailure::RateLimited);
    let sent = stop_alert(&retry, Stopped::TurnRetry, Restore::Automatic, idle());
    assert_eq!(sent, None);
}

#[test]
fn a_blocked_stop_alerts_no_one() {
    let blocked = Protection::idle(EndCause::Blocked);
    let sent = stop_alert(&blocked, Stopped::Blocked, Restore::Automatic, idle());
    assert_eq!(sent, None);
}

#[test]
fn a_restart_alerts_no_one() {
    let restart = Protection::restart();
    let sent = stop_alert(&restart, Stopped::Restart, Restore::Automatic, idle());
    assert_eq!(sent, None);
}

#[test]
fn a_stop_mid_turn_for_load_alerts_though_the_space_waits() {
    let load = Protection::load(Pressure::Memory(
        shoal_protocol::test_support::pressure::IN_USE,
    ));
    let message = stop_message(&load, Stopped::MidTurn, Restore::Automatic, waiting());
    assert!(
        message.starts_with("Stopping claude: critical memory pressure: the machine's"),
        "{message}"
    );
    assert!(
        !message.contains("nothing that will restore it"),
        "{message}"
    );
}

#[test]
fn a_stop_mid_turn_names_a_disabled_recovery() {
    let load = Protection::load(Pressure::Memory(
        shoal_protocol::test_support::pressure::IN_USE,
    ));
    let message = stop_message(&load, Stopped::MidTurn, Restore::RecoveryDisabled, idle());
    assert!(message.contains("recovery.enabled"), "{message}");
}

#[test]
fn a_recorded_stop_restores_a_sleeping_agent_and_one_with_a_resume_command() {
    let load = Protection::load(Pressure::Memory(
        shoal_protocol::test_support::pressure::IN_USE,
    ));
    let idle = Protection::idle(EndCause::IdleSleep);
    let restores = [
        Restore::of(&load, false, true),
        Restore::of(&load, true, false),
        Restore::of(&idle, true, false),
        Restore::of(&idle, false, false),
        Restore::of(&load, true, true),
    ];
    let expected = [
        Restore::NoResumeCommand,
        Restore::RecoveryDisabled,
        Restore::Automatic,
        Restore::Automatic,
        Restore::Automatic,
    ];
    assert_eq!(restores, expected);
}

#[test]
fn a_stop_tells_of_an_unsaved_handoff() {
    let (agent, execution, space) = (agent(), EXECUTION.into(), SpaceSelector::from("7"));
    let load = Protection::load(Pressure::Memory(
        shoal_protocol::test_support::pressure::IN_USE,
    ));
    let stop = Stop {
        agent: &agent,
        execution: &execution,
        space: &space,
        protection: &load,
        stopped: Stopped::MidTurn,
        restore: Restore::Automatic,
        handoff_saved: false,
    };
    let message = alert(&End::Stop(stop), idle()).unwrap().message;
    assert!(message.contains("handoff could not be saved"), "{message}");
}

#[test]
fn no_stop_of_a_done_space_alerts() {
    let load = Protection::load(Pressure::Memory(
        shoal_protocol::test_support::pressure::IN_USE,
    ));
    let sent = stop_alert(&load, Stopped::MidTurn, Restore::Unrecorded, done());
    assert_eq!(sent, None);
}

/// An exit with `exit_code` from a space with a worktree or without, as
/// `worktree` says, its processes proven stopped as `complete` says.
fn exit(worktree: bool, exit_code: Option<i32>, complete: bool) -> Exit<'static> {
    static AGENT: std::sync::LazyLock<Agent> = std::sync::LazyLock::new(agent);
    Exit {
        agent: &AGENT,
        space: 7.into(),
        worktree,
        exit_code,
        complete,
        oom_kills: 0,
        stop: None,
        announced_removal: false,
    }
}

/// The message of the exit alert, which must go.
fn exit_message(exit: Exit<'_>, state: SpaceState) -> String {
    let sent = alert(&End::Exit(exit), state).expect("the exit alerts");
    assert_eq!(sent.kind, AlertKind::AgentExited);
    sent.message
}

#[test]
fn an_exit_of_a_space_that_is_not_done_alerts_with_its_code() {
    let message = exit_message(exit(true, Some(1), true), waiting());
    assert_eq!(message, "claude exited with code 1");
}

#[test]
fn an_exit_that_leaves_processes_behind_names_the_stop() {
    let message = exit_message(exit(true, Some(0), false), idle());
    assert!(message.contains("shoal stop s7"), "{message}");
}

#[test]
fn a_disconnect_alerts() {
    let message = exit_message(exit(true, None, true), idle());
    assert!(message.contains("disconnected"), "{message}");
}

#[test]
fn an_exit_counts_the_oom_kills() {
    let killed = Exit {
        oom_kills: 2,
        ..exit(false, Some(0), true)
    };
    let message = exit_message(killed, idle());
    assert!(message.contains("killed 2 of its processes"), "{message}");
}

#[test]
fn a_chats_clean_exit_alerts_no_one() {
    let clean = exit(false, Some(0), true);
    assert_eq!(alert(&End::Exit(clean), idle()), None);
}

#[test]
fn no_end_an_announced_removal_asked_for_alerts() {
    let killed = |exit_code, complete| Exit {
        announced_removal: true,
        ..exit(true, exit_code, complete)
    };
    for removed in [
        killed(Some(143), true),
        killed(Some(0), false),
        killed(None, false),
    ] {
        assert_eq!(alert(&End::Exit(removed), idle()), None);
    }
}

#[test]
fn no_exit_of_a_done_space_alerts() {
    let failed = Exit {
        oom_kills: 1,
        ..exit(true, Some(143), false)
    };
    assert_eq!(alert(&End::Exit(failed), done()), None);
}

#[test]
fn an_exit_after_a_stop_names_its_restore() {
    let execution = ExecutionId::from(EXECUTION);
    let stop = |recovery_record| StopEnd {
        execution: &execution,
        cause: &EndCause::Pressure {
            load: shoal_protocol::agent_ends::Load::Memory,
            reading: None,
        },
        restore_cancelled: Some(&EndCause::WorkDone),
        recovery_record,
    };
    let stopped = |recovery_record| Exit {
        stop: Some(stop(recovery_record)),
        ..exit(true, Some(143), true)
    };
    let message = exit_message(stopped(true), idle());
    assert!(
        message.starts_with("claude stopped after critical memory pressure (with code 143); its automatic restore was cancelled: the assignment is done; resume with shoal resume s7 --execution run-1"),
        "{message}"
    );
    let message = exit_message(stopped(false), idle());
    assert!(message.contains("recovery record unavailable"), "{message}");
}
