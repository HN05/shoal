use super::*;
use crate::control::ProtectionExt;

const EXECUTION: &str = "run-1";

fn agent() -> Agent {
    Agent::from("claude")
}

fn waiting() -> SpaceState {
    SpaceState {
        done: false,
        waits: true,
    }
}

fn idle() -> SpaceState {
    SpaceState::default()
}

fn done() -> SpaceState {
    SpaceState {
        done: true,
        waits: false,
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
    let load = StopCause::Protection {
        reason: "memory".into(),
    };
    let cases = [
        (StopCause::Restart, false, Stopped::Restart),
        (StopCause::Blocked, true, Stopped::Blocked),
        (StopCause::TurnRetry, true, Stopped::TurnRetry),
        (StopCause::IdleSleep, true, Stopped::BetweenTurns),
        (StopCause::MakingRoom, true, Stopped::BetweenTurns),
        (load.clone(), true, Stopped::BetweenTurns),
        (load, false, Stopped::MidTurn),
    ];
    for (cause, between_turns, stopped) in cases {
        assert_eq!(Stopped::of(&cause, between_turns), stopped, "{cause:?}");
    }
}

#[test]
fn an_idle_stop_of_a_space_that_waits_alerts_no_one() {
    let away = Protection::away();
    let sent = stop_alert(&away, Stopped::BetweenTurns, Restore::Automatic, waiting());
    assert_eq!(sent, None);
}

#[test]
fn an_idle_stop_with_nothing_to_wait_on_says_so() {
    let away = Protection::away();
    let message = stop_message(&away, Stopped::BetweenTurns, Restore::Automatic, idle());
    assert!(
        message.contains("nothing that will restore it"),
        "{message}"
    );
    assert!(
        message.contains("shoal resume 7 --execution run-1"),
        "{message}"
    );
}

#[test]
fn an_idle_stop_without_an_automatic_restore_alerts_though_the_space_waits() {
    let away = Protection::away();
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
    let blocked = Protection::blocked();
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
    let load = Protection::load("memory pressure");
    let message = stop_message(&load, Stopped::MidTurn, Restore::Automatic, waiting());
    assert!(
        message.starts_with("Stopping claude: memory pressure;"),
        "{message}"
    );
    assert!(
        !message.contains("nothing that will restore it"),
        "{message}"
    );
}

#[test]
fn a_stop_mid_turn_names_a_disabled_recovery() {
    let load = Protection::load("memory pressure");
    let message = stop_message(&load, Stopped::MidTurn, Restore::RecoveryDisabled, idle());
    assert!(message.contains("recovery.enabled"), "{message}");
}

#[test]
fn a_stop_tells_of_an_unsaved_handoff() {
    let (agent, execution, space) = (agent(), EXECUTION.into(), SpaceSelector::from("7"));
    let load = Protection::load("memory pressure");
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
    let load = Protection::load("memory pressure");
    let sent = stop_alert(&load, Stopped::MidTurn, Restore::Unrecorded, done());
    assert_eq!(sent, None);
}

/// An exit with `exit_code` from a space of `kind`, its processes proven
/// stopped as `complete` says.
fn exit(kind: SpaceKind, exit_code: Option<i32>, complete: bool) -> Exit<'static> {
    static AGENT: std::sync::LazyLock<Agent> = std::sync::LazyLock::new(agent);
    Exit {
        agent: &AGENT,
        space: 7.into(),
        kind,
        exit_code,
        complete,
        oom_kills: 0,
        stop: None,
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
    let message = exit_message(exit(SpaceKind::Workspace, Some(1), true), waiting());
    assert_eq!(message, "claude exited with code 1");
}

#[test]
fn an_exit_that_leaves_processes_behind_names_the_stop() {
    let message = exit_message(exit(SpaceKind::Workspace, Some(0), false), idle());
    assert!(message.contains("shoal stop 7"), "{message}");
}

#[test]
fn a_disconnect_alerts() {
    let message = exit_message(exit(SpaceKind::Workspace, None, true), idle());
    assert!(message.contains("disconnected"), "{message}");
}

#[test]
fn an_exit_counts_the_oom_kills() {
    let killed = Exit {
        oom_kills: 2,
        ..exit(SpaceKind::Chat, Some(0), true)
    };
    let message = exit_message(killed, idle());
    assert!(message.contains("killed 2 of its processes"), "{message}");
}

#[test]
fn a_chats_clean_exit_alerts_no_one() {
    let clean = exit(SpaceKind::Chat, Some(0), true);
    assert_eq!(alert(&End::Exit(clean), idle()), None);
}

#[test]
fn no_exit_of_a_done_space_alerts() {
    let failed = Exit {
        oom_kills: 1,
        ..exit(SpaceKind::Workspace, Some(143), false)
    };
    assert_eq!(alert(&End::Exit(failed), done()), None);
}

#[test]
fn an_exit_after_a_stop_names_its_restore() {
    let execution = ExecutionId::from(EXECUTION);
    let stop = |recovery_record| StopEnd {
        execution: &execution,
        reason: "memory pressure",
        restore_cancelled: Some("its space was removed"),
        recovery_record,
    };
    let stopped = |recovery_record| Exit {
        stop: Some(stop(recovery_record)),
        ..exit(SpaceKind::Workspace, Some(143), true)
    };
    let message = exit_message(stopped(true), idle());
    assert!(
        message.starts_with("claude stopped after memory pressure (with code 143); its automatic restore was cancelled: its space was removed; resume with shoal resume 7 --execution run-1"),
        "{message}"
    );
    let message = exit_message(stopped(false), idle());
    assert!(message.contains("recovery record unavailable"), "{message}");
}
