//! Events of a connected execution that does not wait for its restore.
use super::*;
use crate::control::ProtectionExt as _;
use crate::saved_agents::pauses::Halt;
use shoal_protocol::executions::Restorer;

fn stopping(asked: AskedStop, prior: bool) -> Connection {
    at(Phase::Stopping(Stop {
        asked,
        prior,
        halt: None,
        recovering: false,
    }))
}

#[test]
fn a_stop_pauses_a_running_agent_for_its_request() {
    let decision = on(
        running(),
        &stopped_for(StopRequest::manual()),
        Event::StopAsked,
    );
    assert!(
        matches!(
            only_sent(&decision),
            Control::Pause {
                cause: EndCause::UserStop,
                ..
            }
        ),
        "{decision:?}"
    );
    let Phase::Stopping(stop) = &decision.connection.phase else {
        panic!("{decision:?}");
    };
    assert_eq!(stop.asked, AskedStop::Saving);
    assert!(!stop.recovering);
    let cause = &decision.connection.ending.stop_cause;
    assert_eq!(*cause, Some(EndCause::UserStop));
}

#[test]
fn a_protection_stop_restores_the_agent_while_the_policy_recovers() {
    let decision = on(running(), &protected(), Event::StopAsked);
    assert!(
        matches!(
            only_sent(&decision),
            Control::OverloadStop { recover: true, .. }
        ),
        "{decision:?}"
    );
    // An update waits for the restore.
    assert!(
        matches!(decision.steps[0], Step::Hold(Hold::TryTake)),
        "{decision:?}"
    );
    let disabled = Records {
        recovery_enabled: false,
        ..protected()
    };
    let decision = on(running(), &disabled, Event::StopAsked);
    assert!(
        matches!(
            only_sent(&decision),
            Control::OverloadStop { recover: false, .. }
        ),
        "{decision:?}"
    );
    assert_eq!(decision.steps.len(), 1, "{decision:?}");
}

#[test]
fn an_idle_stop_restores_the_agent_whatever_the_policy() {
    let idle = Records {
        protection: Some(Protection::idle(EndCause::IdleSleep)),
        recovery_enabled: false,
        ..records()
    };
    let decision = on(running(), &idle, Event::StopAsked);
    assert!(
        matches!(
            only_sent(&decision),
            Control::OverloadStop { recover: true, .. }
        ),
        "{decision:?}"
    );
}

#[test]
fn an_agent_that_does_not_recover_is_stopped_without_its_restore() {
    let execution = Execution {
        recover: false,
        ..agent()
    };
    let decision = decide(&execution, running(), &protected(), Event::StopAsked);
    assert!(
        matches!(
            only_sent(&decision),
            Control::OverloadStop { recover: false, .. }
        ),
        "{decision:?}"
    );
}

#[test]
fn a_restart_stops_the_agent_to_restore_it_whatever_the_policy() {
    let disabled = Records {
        recovery_enabled: false,
        ..restarting()
    };
    let decision = on(running(), &disabled, Event::StopAsked);
    assert!(
        matches!(
            only_sent(&decision),
            Control::OverloadStop {
                recover: true,
                protection,
                ..
            } if protection.cause == EndCause::Restart
        ),
        "{decision:?}"
    );
}

#[test]
fn a_shutdown_detaches_a_wrapper_that_reattaches_even_from_protection() {
    let shutting_down = Records {
        shutting_down: true,
        ..protected()
    };
    let decision = on(running(), &shutting_down, Event::StopAsked);
    assert!(
        matches!(only_sent(&decision), Control::Detach),
        "{decision:?}"
    );
    assert_eq!(decision.end, Some(End::Detached));
}

#[test]
fn a_shutdown_stops_a_wrapper_that_stops_with_the_daemon() {
    let execution = Execution {
        reattach: false,
        ..agent()
    };
    let shutting_down = Records {
        shutting_down: true,
        ..stopped_for(StopRequest::shutdown(EndCause::Shutdown))
    };
    let decision = decide(&execution, running(), &shutting_down, Event::StopAsked);
    assert!(
        matches!(only_sent(&decision), Control::Pause { shutdown: true, .. }),
        "{decision:?}"
    );
    assert_eq!(decision.end, None);
}

#[test]
fn a_stop_waits_until_the_child_runs_and_reaches_it_once() {
    let records = stopped_for(StopRequest::manual());
    for connection in [
        Connection::registered(),
        stopping(AskedStop::Saving, false),
        at(Phase::Paused),
    ] {
        let decision = on(connection.clone(), &records, Event::StopAsked);
        assert!(decision.steps.is_empty(), "{decision:?}");
        assert_eq!(decision.connection, connection);
    }
}

#[test]
fn a_stop_that_keeps_the_place_tells_the_wrapper_whether_it_saves_or_not() {
    let conversion = on(
        running(),
        &stopped_for(StopRequest::conversion()),
        Event::StopAsked,
    );
    assert!(
        matches!(
            only_sent(&conversion),
            Control::Stop {
                keep_place: true,
                ..
            }
        ),
        "{conversion:?}"
    );
    let removal = StopRequest::restorable_removal().keeping_place();
    let converted = on(running(), &stopped_for(removal), Event::StopAsked);
    assert!(
        matches!(
            only_sent(&converted),
            Control::Pause {
                keep_place: true,
                removed: true,
                ..
            }
        ),
        "{converted:?}"
    );
    let command = Execution {
        agent: false,
        ..agent()
    };
    let records = stopped_for(StopRequest::conversion());
    let stopped = decide(&command, running(), &records, Event::StopAsked);
    assert!(
        matches!(
            only_sent(&stopped),
            Control::Stop {
                keep_place: false,
                ..
            }
        ),
        "{stopped:?}"
    );
}

/// #4702: the wrapper's command had exited, so it ignored the stop and
/// saved nothing for it.
#[test]
fn an_exit_that_crosses_a_saving_stop_is_the_agents_own() {
    let decision = on(stopping(AskedStop::Saving, false), &records(), exit(0));
    assert!(!stopped(&decision), "{decision:?}");
}

#[test]
fn an_exit_after_a_stop_that_saves_nothing_is_the_stops() {
    let decision = on(stopping(AskedStop::NotSaving, false), &records(), exit(1));
    assert!(stopped(&decision), "{decision:?}");
}

#[test]
fn an_exit_after_a_pause_here_is_the_stops() {
    for phase in [Phase::Paused, Phase::Saving] {
        let decision = on(at(phase), &records(), exit(0));
        assert!(stopped(&decision), "{decision:?}");
    }
}

#[test]
fn an_exit_is_the_previous_daemons_stop_once_the_agent_was_saved_for_it() {
    let saved = Records {
        saved: SavedStop::Paused,
        ..records()
    };
    let prior = Some(AskedStop::Saving);
    let decision = on(at(Phase::Running { prior }), &saved, exit(0));
    assert!(stopped(&decision), "{decision:?}");
    let decision = on(stopping(AskedStop::Saving, true), &saved, exit(0));
    assert!(stopped(&decision), "{decision:?}");
    let decision = on(at(Phase::Running { prior }), &records(), exit(0));
    assert!(!stopped(&decision), "{decision:?}");
}

#[test]
fn a_reattached_exit_is_a_stop_no_request_records_once_the_agent_was_saved_for_it() {
    let saved = Records {
        saved: SavedStop::Paused,
        ..records()
    };
    let reattached = Some(AskedStop::None);
    let decision = on(at(Phase::Running { prior: reattached }), &saved, exit(0));
    assert!(stopped(&decision), "{decision:?}");
    // A handoff saved before a stop that never arrived shows no pause.
    let handoff = Records {
        saved: SavedStop::Handoff,
        ..records()
    };
    for unpaused in [records(), handoff] {
        let decision = on(at(Phase::Running { prior: reattached }), &unpaused, exit(0));
        assert!(!stopped(&decision), "{decision:?}");
    }
    // A wrapper this daemon started saves its agent only on this connection.
    let decision = on(at(Phase::Running { prior: None }), &saved, exit(0));
    assert!(!stopped(&decision), "{decision:?}");
}

#[test]
fn an_exit_keeps_the_memory_its_pause_reported_unless_it_reports_its_own() {
    let paused = Some(ScopeMemory {
        oom_kills: 1,
        peak: 1,
    });
    let mut connection = at(Phase::Paused);
    connection.ending.memory.paused(paused);
    let decision = on(connection, &records(), exit(0));
    assert_eq!(decision.connection.ending.memory.last(), paused);
}

#[test]
fn a_started_child_runs_and_takes_what_its_resume_claimed() {
    let child = StartedChild {
        account: None,
        child: None,
        group_id: 7,
        restored: true,
        restored_from: Vec::new(),
        reports_status: true,
    };
    let decision = on(resumed(true), &records(), Event::Started(child));
    assert_eq!(decision.connection.phase, Phase::Running { prior: None });
    assert!(!decision.connection.resuming());
    assert!(decision.connection.ending.started);
    assert!(
        matches!(
            decision.steps[..],
            [
                Step::ReportStatus,
                Step::AcknowledgeStart {
                    resumed_here: true,
                    restored_record: true,
                    ..
                }
            ]
        ),
        "{decision:?}"
    );
}

#[test]
fn a_failed_acknowledgement_ends_the_connection() {
    let decision = on(
        running(),
        &records(),
        Event::Acknowledged(Err("gone".into())),
    );
    assert_eq!(decision.end, Some(End::Failed("gone".into())));
}

#[test]
fn an_exited_child_is_released_under_the_update_hold() {
    let decision = on(running(), &records(), Event::ChildExited);
    assert!(
        matches!(
            decision.steps[..],
            [Step::Hold(Hold::Take), Step::ReleaseChild]
        ),
        "{decision:?}"
    );
    let released = on(running(), &records(), Event::ChildReleased(Ok(())));
    assert!(
        matches!(only_sent(&released), Control::ChildReleased),
        "{released:?}"
    );
}

#[test]
fn a_refused_request_stops_the_command_for_its_refusal() {
    let refused = Event::Reregistered(Err("the space went".into()));
    let decision = on(running(), &records(), refused);
    assert!(
        matches!(
            only_sent(&decision),
            Control::Stop {
                cause: Some(EndCause::Refused { .. }),
                ..
            }
        ),
        "{decision:?}"
    );
    let cause = decision.connection.ending.stop_cause.clone();
    assert_eq!(
        cause,
        Some(EndCause::Refused {
            error: "the space went".into()
        })
    );
    // Its exit is then the refusal's.
    let decision = on(decision.connection, &records(), exit(1));
    assert!(stopped(&decision), "{decision:?}");
}

#[test]
fn a_refusal_before_the_resumed_child_starts_leaves_its_restore_failed() {
    let refused = Event::Reregistered(Err("the space went".into()));
    let decision = on(resumed(true), &records(), refused);
    assert!(decision.connection.resuming(), "{decision:?}");
    let decision = on(decision.connection, &records(), exit(1));
    assert!(decision.connection.resuming(), "{decision:?}");
}

#[test]
fn a_wrapper_registers_again_under_the_update_hold() {
    let decision = on(running(), &records(), Event::Register { origin: None });
    assert!(
        matches!(
            decision.steps[..],
            [Step::Hold(Hold::Take), Step::RegisterAgain { origin: None }]
        ),
        "{decision:?}"
    );
}

#[test]
fn a_stopped_command_is_kept_or_its_failure_told() {
    let report = shoal_ids::report_ids::ReportId::generate();
    let argv = vec!["make".to_owned()];
    let decision = on(
        running(),
        &records(),
        Event::CommandStopped { argv, report },
    );
    assert!(
        matches!(decision.steps[..], [Step::KeepCommand { .. }]),
        "{decision:?}"
    );
    let failed = on(
        running(),
        &records(),
        Event::CommandKept(Err("full".into())),
    );
    assert!(
        matches!(only_sent(&failed), Control::CommandNotKept { error } if error == "full"),
        "{failed:?}"
    );
}

#[test]
fn an_ended_wait_leaves_the_restore_to_the_agent_queue() {
    let ended = Event::WaitEnded {
        environment: Default::default(),
    };
    let decision = on(running(), &records(), ended);
    assert!(
        matches!(decision.steps[..], [Step::LeaveRestoreToQueue { .. }]),
        "{decision:?}"
    );
    let left = on(running(), &records(), Event::RestoreLeft(Restorer::Queue));
    assert!(
        matches!(
            only_sent(&left),
            Control::Saved {
                restorer: Restorer::Queue
            }
        ),
        "{left:?}"
    );
}

#[test]
fn a_pause_saves_the_agent_for_the_stop_the_daemon_sent() {
    let halt = Halt::Pause {
        cause: Some(EndCause::UserStop),
    };
    let mut connection = at(Phase::Stopping(Stop {
        asked: AskedStop::Saving,
        prior: false,
        halt: Some(halt.clone()),
        recovering: false,
    }));
    connection.ending.stop_cause = Some(EndCause::UserStop);
    let decision = on(
        connection,
        &records(),
        Event::Paused(PauseReport::default()),
    );
    assert_eq!(decision.connection.phase, Phase::Saving);
    assert!(decision.connection.ending.handoff_claimed);
    assert!(
        matches!(
            &decision.steps[..],
            [
                Step::RecordPause {
                    cause: Some(EndCause::UserStop),
                    ..
                },
                Step::SaveAgent { halt: saved, .. }
            ] if *saved == halt
        ),
        "{decision:?}"
    );
}

#[test]
fn a_saved_agent_the_user_restores_lets_its_wrapper_finish() {
    let saved = Event::AgentSaved(Ok(Restorer::User));
    let decision = on(at(Phase::Saving), &records(), saved);
    assert_eq!(decision.connection.phase, Phase::Paused);
    assert!(
        matches!(
            decision.steps[..],
            [Step::Send(Control::Saved {
                restorer: Restorer::User
            })]
        ),
        "{decision:?}"
    );
}

#[test]
fn a_protection_stop_without_a_restore_stops_its_survivors() {
    let saved = Event::AgentSaved(Ok(Restorer::User));
    let decision = on(at(Phase::Saving), &protected(), saved);
    assert!(
        matches!(decision.steps[..], [Step::Send(_), Step::StopSurvivors]),
        "{decision:?}"
    );
}

#[test]
fn a_saved_agent_its_wrapper_restores_waits_for_its_restore() {
    let saved = Event::AgentSaved(Ok(Restorer::Wrapper));
    let decision = on(at(Phase::Saving), &protected(), saved);
    assert!(
        matches!(
            decision.connection.phase,
            Phase::Waiting(Wait::Recovery(Recovery {
                step: RecoveryStep::Proving,
                ..
            }))
        ),
        "{decision:?}"
    );
    assert!(
        matches!(
            decision.steps[..],
            [
                Step::Send(Control::Saved { .. }),
                Step::Hold(Hold::TryTake),
                Step::Prove { .. }
            ]
        ),
        "{decision:?}"
    );
}

#[test]
fn an_unsaved_agent_ends_the_connection() {
    let saved = Event::AgentSaved(Err("disk full".into()));
    let decision = on(at(Phase::Saving), &records(), saved);
    assert_eq!(decision.end, Some(End::Failed("disk full".into())));
}

/// The previous daemon recorded the pause as it saved the agent, so the
/// space's log keeps one stop, with the cause that daemon sent.
#[test]
fn a_wrapper_that_reattached_waiting_continues_its_wait_without_recording_or_saving_again() {
    let connection = Connection::reattached(None, true, true);
    let reattached = Event::ReattachedWaiting(EarlierPause::Recorded);
    let decision = on(connection, &protected(), reattached);
    assert!(
        matches!(
            decision.steps[..],
            [Step::Hold(Hold::TryTake), Step::Prove { .. }]
        ),
        "{decision:?}"
    );
}

/// The previous daemon went before it heard the pause its stop saved, so
/// the reattached wrapper's connection records it, without saving again.
#[test]
fn a_wrapper_that_reattached_waiting_records_the_pause_the_previous_daemon_did_not_hear() {
    let connection = Connection::reattached(None, true, true);
    let reattached = Event::ReattachedWaiting(EarlierPause::Unheard);
    let decision = on(connection, &protected(), reattached);
    assert!(
        matches!(
            decision.steps[..],
            [
                Step::RecordPause { .. },
                Step::Hold(Hold::TryTake),
                Step::Prove { .. }
            ]
        ),
        "{decision:?}"
    );
}

#[test]
fn a_pause_whose_restore_nothing_awaits_is_cancelled_for_its_stop() {
    let connection = Connection::reattached(Some(StopRequest::manual()), true, true);
    let records = stopped_for(StopRequest::manual());
    let reattached = Event::ReattachedWaiting(EarlierPause::Recorded);
    let decision = on(connection, &records, reattached);
    assert_eq!(decision.connection.phase, Phase::Paused);
    assert!(
        matches!(
            sent(&decision)[..],
            [Control::Stop {
                cause: Some(EndCause::UserStop),
                ..
            }]
        ),
        "{decision:?}"
    );
    assert_eq!(decision.connection.ending.restore_cancelled, None);
}

#[test]
fn a_lost_connection_ends_it() {
    let error = "execution disconnected".to_owned();
    let decision = on(running(), &records(), Event::Disconnected { error });
    assert!(matches!(decision.end, Some(End::Failed(_))), "{decision:?}");
}

#[test]
fn a_wake_without_a_waiting_restore_does_nothing() {
    let decision = on(running(), &records(), Event::Wake);
    assert!(decision.steps.is_empty(), "{decision:?}");
}
