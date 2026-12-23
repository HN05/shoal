//! The end of an execution: each way an agent ends, and the rules every end
//! keeps.
use super::properties::records_of;
use super::*;
use crate::executions::decide::exit::{
    AgentEnd, EndKind, ExitDecision, ExitRecords, FailedRestore, Preparation, ProtectionEnd,
    Reported, Session, exit, preparation,
};
use proptest::prelude::*;

fn ended(code: i32) -> Exit {
    Exit { code, error: None }
}

/// What `records` held of an agent whose space's work is unfinished, in a
/// space that takes a queued restore.
fn held(records: Records) -> ExitRecords {
    ExitRecords {
        records,
        space_done: false,
        takes_restore: true,
    }
}

/// An ending whose wrapper ran its child.
fn started() -> Ending {
    Ending {
        started: true,
        ..Ending::default()
    }
}

/// An ending whose daemon resumed the agent here, whose restored child never
/// started.
fn resuming() -> Ending {
    Ending {
        resuming: Some(Resuming {
            restored_record: true,
        }),
        ..Ending::default()
    }
}

/// The end of an [`agent`] that reported `exit`, a stop's when `stopped`,
/// with its processes proven stopped.
fn finished(ending: &Ending, end: &Exit, stopped: bool, records: &ExitRecords) -> ExitDecision {
    let reported = Reported::Exit { exit: end, stopped };
    exit(&agent(), ending, reported, true, records)
}

fn exited(code: i32) -> EndKind {
    EndKind::Exited { code: Some(code) }
}

#[test]
fn an_agent_that_exits_on_its_own_keeps_its_session_for_unfinished_work() {
    let decision = finished(&started(), &ended(3), false, &held(records()));
    assert_eq!(decision.session, Some(Session::KeepLast));
    assert_eq!(decision.end.map(|end| end.kind), Some(exited(3)));
    assert_eq!(decision.acknowledge, Some(true));
    assert!(decision.end_restore && decision.post_exit);
    assert_eq!(decision.restore_failed, None);
}

#[test]
fn an_agent_that_exits_once_its_space_is_done_keeps_nothing() {
    let done = ExitRecords {
        space_done: true,
        ..held(records())
    };
    let decision = finished(&started(), &ended(0), false, &done);
    assert_eq!(decision.session, Some(Session::Forget));
    assert_eq!(decision.end.map(|end| end.kind), Some(exited(0)));
}

#[test]
fn an_agent_a_stop_ended_records_the_stops_cause_and_no_session() {
    let ending = Ending {
        stop_cause: Some(EndCause::UserStop),
        ..started()
    };
    let decision = finished(&ending, &ended(0), true, &held(records()));
    assert_eq!(decision.session, Some(Session::Forget));
    let end = decision.end.unwrap();
    let cause = Some(EndCause::UserStop);
    assert_eq!(end.kind, EndKind::Stopped { cause });
    // Its alert still reads the reported code.
    assert_eq!(end.code, Some(0));
}

#[test]
fn an_agent_ends_for_an_announced_removal_whether_it_stopped_or_exited_first() {
    let ending = Ending {
        stop_cause: Some(EndCause::Removal),
        ..started()
    };
    let cleanup = held(stopped_for(StopRequest::restorable_removal().announced()));
    for stopped in [true, false] {
        let decision = finished(&ending, &ended(143), stopped, &cleanup);
        assert!(
            decision.end.unwrap().announced_removal,
            "stopped: {stopped}"
        );
    }
    let manual = held(stopped_for(StopRequest::restorable_removal()));
    let decision = finished(&ending, &ended(143), true, &manual);
    assert!(!decision.end.unwrap().announced_removal);
    let user_stop = held(stopped_for(StopRequest::manual()));
    let decision = finished(&started(), &ended(143), true, &user_stop);
    assert!(!decision.end.unwrap().announced_removal);
}

#[test]
fn a_failed_restore_with_its_record_queues_again_instead_of_ending_the_agent() {
    let exit = Exit {
        code: 127,
        error: Some("no binary".into()),
    };
    // A handoff holds the agent as a pause's record does.
    for saved in [SavedStop::Paused, SavedStop::Handoff] {
        let saved = Records { saved, ..records() };
        let decision = finished(&resuming(), &exit, false, &held(saved));
        let requeued = FailedRestore {
            exit: exit.clone(),
            requeue: true,
        };
        assert_eq!(decision.restore_failed, Some(requeued));
        assert!(decision.release_restore);
        assert_eq!(decision.end, None);
        // It never ran, so it keeps no session of its own.
        assert_eq!(decision.session, Some(Session::Forget));
    }
}

#[test]
fn a_failed_restore_the_queue_cannot_take_ends_the_agent() {
    let saved = Records {
        saved: SavedStop::Paused,
        ..records()
    };
    let not_ready = ExitRecords {
        takes_restore: false,
        ..held(saved.clone())
    };
    let unsaved = held(records());
    for (records, complete) in [(&not_ready, true), (&unsaved, true), (&held(saved), false)] {
        let reported = Reported::Exit {
            exit: &ended(1),
            stopped: false,
        };
        let decision = exit(&agent(), &resuming(), reported, complete, records);
        let failed = decision.restore_failed.unwrap();
        assert!(!failed.requeue, "{records:?}, complete: {complete}");
        assert_eq!(decision.end.map(|end| end.kind), Some(exited(1)));
    }
}

#[test]
fn a_restart_that_continues_in_a_new_wrapper_ends_nothing() {
    let renewing = Records {
        restart: Some(RestartState::Renewing),
        ..records()
    };
    let decision = finished(&started(), &ended(0), true, &held(renewing.clone()));
    assert_eq!(decision.end, None);
    assert_eq!(decision.renew, Some(true));
    assert!(!decision.post_exit);
    // An unverified end leaves the restart to the wrapper that reattaches.
    let reported = Reported::Exit {
        exit: &ended(0),
        stopped: true,
    };
    let unverified = exit(&agent(), &started(), reported, false, &held(renewing));
    assert_eq!(unverified.renew, Some(false));
}

#[test]
fn an_unclaimed_handoff_of_a_protection_stop_goes_once_the_end_is_verified() {
    let saved = Records {
        saved: SavedStop::Paused,
        ..protected()
    };
    let decision = finished(&started(), &ended(0), true, &held(saved.clone()));
    assert!(decision.discard_handoff);
    assert_eq!(decision.end.unwrap().stop, None);

    let claimed = Ending {
        handoff_claimed: true,
        restore_cancelled: Some(EndCause::UserStop),
        ..started()
    };
    let decision = finished(&claimed, &ended(0), false, &held(saved));
    assert!(!decision.discard_handoff);
    let stop = ProtectionEnd {
        cause: memory().cause,
        restore_cancelled: Some(EndCause::UserStop),
        recovery_record: false,
    };
    // Its own exit keeps its session in place of the recovery record.
    assert_eq!(decision.session, Some(Session::KeepLast));
    assert_eq!(decision.end.unwrap().stop, Some(stop));
}

#[test]
fn a_protection_stops_recovery_record_stays_beside_a_stops_end() {
    let saved = Records {
        saved: SavedStop::Paused,
        ..protected()
    };
    let claimed = Ending {
        handoff_claimed: true,
        ..started()
    };
    let decision = finished(&claimed, &ended(0), true, &held(saved));
    let stop = decision.end.and_then(|end| end.stop).unwrap();
    assert!(stop.recovery_record);
}

#[test]
fn a_restarts_unclaimed_handoff_goes_too() {
    let decision = finished(&started(), &ended(0), true, &held(restarting()));
    assert!(decision.discard_handoff);
}

#[test]
fn a_lost_connection_records_an_exit_without_a_code_and_acknowledges_nothing() {
    let decision = exit(
        &agent(),
        &started(),
        Reported::Lost,
        false,
        &held(records()),
    );
    let end = AgentEnd {
        kind: EndKind::Exited { code: None },
        code: None,
        complete: false,
        oom_kills: 0,
        stop: None,
        announced_removal: false,
    };
    assert_eq!(decision.end, Some(end));
    assert_eq!(decision.session, None);
    assert_eq!(decision.acknowledge, None);
    // Its wrapper may reattach, so its restore keeps its place.
    assert!(!decision.end_restore);
    assert!(decision.post_exit);
}

#[test]
fn a_command_without_an_agent_is_only_acknowledged() {
    let command = Execution {
        agent: false,
        ..agent()
    };
    let reported = Reported::Exit {
        exit: &ended(0),
        stopped: false,
    };
    let decision = exit(&command, &resuming(), reported, true, &held(restarting()));
    let acknowledged = ExitDecision {
        end_restore: false,
        discard_handoff: false,
        session: None,
        release_restore: false,
        restore_failed: None,
        end: None,
        acknowledge: Some(true),
        renew: None,
        post_exit: false,
    };
    assert_eq!(decision, acknowledged);
}

#[test]
fn only_a_reported_commands_end_stops_survivors_and_only_a_failed_resume_holds_admission() {
    let exit_code = ended(0);
    let reported = Reported::Exit {
        exit: &exit_code,
        stopped: false,
    };
    let (command, setup) = (
        agent(),
        Execution {
            kind: ExecutionKind::Setup,
            ..agent()
        },
    );
    let (resumed, ran) = (resuming(), started());
    let both = Preparation {
        stop_survivors: true,
        admission: true,
    };
    assert_eq!(preparation(&command, &resumed, reported), both);
    let neither = Preparation {
        stop_survivors: false,
        admission: false,
    };
    assert_eq!(preparation(&command, &resumed, Reported::Lost), neither);
    let survivors = Preparation {
        admission: false,
        ..both
    };
    assert_eq!(preparation(&command, &ran, reported), survivors);
    assert!(!preparation(&setup, &ran, reported).stop_survivors);
}

fn exit_records() -> impl Strategy<Value = ExitRecords> {
    (records_of(), any::<bool>(), any::<bool>()).prop_map(|(records, space_done, takes_restore)| {
        ExitRecords {
            records,
            space_done,
            takes_restore,
        }
    })
}

fn endings() -> impl Strategy<Value = Ending> {
    (
        (any::<bool>(), any::<bool>()),
        proptest::option::of(any::<bool>()),
    )
        .prop_map(|((started, handoff_claimed), resuming)| Ending {
            started,
            handoff_claimed,
            stop_cause: Some(EndCause::UserStop),
            resuming: resuming.map(|restored_record| Resuming { restored_record }),
            ..Ending::default()
        })
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// An agent's end is recorded one way only: as its stop or exit, as a
    /// failed restore the queue takes again, or as a restart that goes on
    /// in a new wrapper.
    #[test]
    fn an_agents_end_is_recorded_one_way(
        ending in endings(),
        records in exit_records(),
        reported in any::<Option<bool>>(),
        complete in any::<bool>(),
    ) {
        let exit_code = ended(1);
        let reported = match reported {
            Some(stopped) => Reported::Exit { exit: &exit_code, stopped },
            None => Reported::Lost,
        };
        let decision = exit(&agent(), &ending, reported, complete, &records);
        let requeued = decision.restore_failed.as_ref().is_some_and(|failed| failed.requeue);
        let ways = [decision.end.is_some(), requeued, decision.renew.is_some()];
        prop_assert_eq!(ways.iter().filter(|way| **way).count(), 1, "{:?}", decision);
        prop_assert_eq!(decision.post_exit, decision.renew.is_none());
    }

    /// Only a reported end is acknowledged, keeps a session or ends the
    /// agent's restore, and a session stays only for an exit of the
    /// agent's own, in a space whose work is unfinished.
    #[test]
    fn only_a_reported_own_exit_keeps_a_session(
        ending in endings(),
        records in exit_records(),
        reported in any::<Option<bool>>(),
        complete in any::<bool>(),
    ) {
        let exit_code = ended(1);
        let decision = match reported {
            Some(stopped) => {
                let reported = Reported::Exit { exit: &exit_code, stopped };
                let decision = exit(&agent(), &ending, reported, complete, &records);
                if decision.session == Some(Session::KeepLast) {
                    prop_assert!(!stopped && ending.started && ending.resuming.is_none());
                    prop_assert!(!records.space_done);
                }
                decision
            }
            None => exit(&agent(), &ending, Reported::Lost, complete, &records),
        };
        let reported = reported.is_some();
        prop_assert_eq!(decision.acknowledge.is_some(), reported);
        prop_assert_eq!(decision.session.is_some(), reported);
        prop_assert_eq!(decision.end_restore, reported);
    }

    /// A handoff goes only with a verified end, and only one the agent
    /// never took.
    #[test]
    fn a_handoff_goes_only_with_a_verified_end_the_agent_never_took(
        ending in endings(),
        records in exit_records(),
        complete in any::<bool>(),
    ) {
        let exit_code = ended(0);
        let reported = Reported::Exit { exit: &exit_code, stopped: false };
        let decision = exit(&agent(), &ending, reported, complete, &records);
        if decision.discard_handoff {
            prop_assert!(complete && !ending.handoff_claimed);
        }
    }
}
