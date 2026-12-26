//! Events of a wrapper that waits for its agent's restore.
use super::*;
use crate::control::Pause;
use crate::queue::Grant;

fn recovering(step: RecoveryStep) -> Connection {
    at(Phase::Waiting(Wait::Recovery(Recovery {
        protection: memory(),
        step,
        setback: None,
    })))
}

fn restart_at(step: RestartStep) -> Connection {
    at(Phase::Waiting(Wait::Restart(step)))
}

fn recovery_step(decision: &Decision) -> &RecoveryStep {
    match &decision.connection.phase {
        Phase::Waiting(Wait::Recovery(recovery)) => &recovery.step,
        phase => panic!("{phase:?}"),
    }
}

fn failure(waits_out: bool) -> Failure {
    Failure {
        error: "database or disk is full".into(),
        waits_out,
    }
}

fn resumed() -> Resumed {
    Resumed {
        ports: Vec::new(),
        narrowing: None,
        saved: None,
    }
}

/// Whether `decision` cancels the restore for `cause`, letting the wrapper
/// finish, with `cause` as Shoal's own reason.
fn cancels_for(decision: &Decision, cause: &EndCause) -> bool {
    decision.connection.phase == Phase::Paused
        && decision.task == Slot::Clear
        && decision.connection.ending.restore_cancelled.as_ref() == Some(cause)
        && matches!(
            sent(decision).last(),
            Some(Control::Stop { cause: Some(sent), .. }) if sent == cause
        )
}

#[test]
fn a_proven_stop_checks_the_assignment_then_queues_the_restore() {
    let decision = on(
        recovering(RecoveryStep::Proving),
        &protected(),
        Event::Proven(Ok(Pause::Paused)),
    );
    assert_eq!(
        *recovery_step(&decision),
        RecoveryStep::CheckingDone(Pause::Paused)
    );
    assert!(
        matches!(decision.steps[..], [Step::DoneCancels { .. }]),
        "{decision:?}"
    );
    let decision = on(
        decision.connection,
        &protected(),
        Event::DoneChecked(Ok(false)),
    );
    assert!(
        matches!(decision.steps[..], [Step::QueueRestore]),
        "{decision:?}"
    );
    let decision = on(decision.connection, &protected(), Event::Queued(Ok(())));
    assert_eq!(*recovery_step(&decision), RecoveryStep::Admitting);
    assert_eq!(decision.task, Slot::Set(Task::Admit));
    // The admission may wait indefinitely, so it lets an update through.
    assert!(
        matches!(
            decision.steps[..],
            [Step::Checkpoint, Step::Hold(Hold::Release)]
        ),
        "{decision:?}"
    );
}

#[test]
fn an_admitted_restore_takes_the_hold_back_and_resumes_unless_done() {
    let admitted = Event::Admitted(Ok(Grant::Queue));
    let decision = on(recovering(RecoveryStep::Admitting), &protected(), admitted);
    assert_eq!(
        *recovery_step(&decision),
        RecoveryStep::Rechecking(Grant::Queue)
    );
    assert!(
        matches!(
            decision.steps[..],
            [Step::Hold(Hold::Take), Step::DoneCancels { .. }]
        ),
        "{decision:?}"
    );
    let decision = on(
        decision.connection,
        &protected(),
        Event::DoneChecked(Ok(false)),
    );
    assert!(
        matches!(
            decision.steps[..],
            [Step::ResumeAdmitted {
                grant: Grant::Queue,
                ..
            }]
        ),
        "{decision:?}"
    );
}

#[test]
fn an_admitted_restore_resumes_after_the_stop_its_wait_holds_without_a_record() {
    let rechecking = recovering(RecoveryStep::Rechecking(Grant::Queue));
    let decision = on(rechecking, &records(), Event::DoneChecked(Ok(false)));
    assert!(
        matches!(
            &decision.steps[..],
            [Step::ResumeAdmitted {
                grant: Grant::Queue,
                protection,
            }] if *protection == memory()
        ),
        "{decision:?}"
    );
}

#[test]
fn a_resume_starts_the_restored_agent_and_ends_the_wait() {
    let mut saved = resumed();
    saved.saved = Some(Box::new(crate::execution::recovery::LastSession {
        narrowing: Default::default(),
        mode: "worker".into(),
        model: Default::default(),
        execution: "e1".into(),
        agent: "claude".into(),
        session: Some("s1".into()),
        moved: false,
        copied: None,
        origin: None,
        stop: None,
        turn: None,
        converted: false,
        handoff: None,
    }));
    let mut connection = recovering(RecoveryStep::Resuming);
    connection.ending.handoff_claimed = true;
    let decision = on(connection, &protected(), Event::Resumed(Ok(Some(saved))));
    assert_eq!(decision.connection.phase, Phase::Starting);
    let resuming = Some(Resuming {
        restored_record: true,
    });
    assert_eq!(decision.connection.ending.resuming, resuming);
    assert!(!decision.connection.ending.handoff_claimed);
    assert_eq!(
        (decision.task.clone(), decision.wake.clone()),
        (Slot::Clear, Slot::Clear)
    );
    assert!(
        matches!(decision.steps[..], [Step::Resume(_)]),
        "{decision:?}"
    );
}

#[test]
fn a_resume_a_stop_got_ahead_of_is_cancelled_for_that_stop() {
    let records = stopped_for(StopRequest::manual());
    let decision = on(
        recovering(RecoveryStep::Resuming),
        &records,
        Event::Resumed(Ok(None)),
    );
    assert_eq!(decision.connection.phase, Phase::Paused);
    assert!(
        matches!(
            only_sent(&decision),
            Control::Stop {
                cause: Some(EndCause::UserStop),
                ..
            }
        ),
        "{decision:?}"
    );
    // Someone asked for the stop, who knows of it.
    assert_eq!(decision.connection.ending.restore_cancelled, None);
}

#[test]
fn survivors_hold_the_restore_back_until_they_stop() {
    let unproven = Pause::Unproven("pid 7 survives".into());
    let decision = on(
        recovering(RecoveryStep::Queueing(unproven)),
        &protected(),
        Event::Queued(Ok(())),
    );
    assert_eq!(*recovery_step(&decision), RecoveryStep::Surviving);
    assert!(
        matches!(
            &decision.steps[..],
            [
                Step::NotifyRestoreWaits { issue },
                Step::Tell(Control::RestoreWaits { .. })
            ] if issue == "pid 7 survives"
        ),
        "{decision:?}"
    );
    assert!(
        matches!(decision.task, Slot::Set(Task::Sleep(_))),
        "{decision:?}"
    );
    let decision = on(decision.connection, &protected(), Event::Elapsed);
    assert!(
        matches!(decision.steps[..], [Step::Prove { patience }] if patience.is_zero()),
        "{decision:?}"
    );
    let still = Event::Proven(Ok(Pause::Unproven("pid 7 survives".into())));
    let decision = on(decision.connection, &protected(), still);
    assert!(
        matches!(decision.steps[..], [Step::RestartWaits { .. }]),
        "{decision:?}"
    );
    let decision = on(
        decision.connection,
        &protected(),
        Event::Proven(Ok(Pause::Paused)),
    );
    assert_eq!(*recovery_step(&decision), RecoveryStep::Admitting);
}

#[test]
fn a_wrapper_that_cannot_hear_what_holds_its_restore_back_is_not_told() {
    let execution = Execution {
        hears_restore_waits: false,
        ..agent()
    };
    let unproven = Pause::Unproven("pid 7 survives".into());
    let decision = decide(
        &execution,
        recovering(RecoveryStep::Queueing(unproven)),
        &protected(),
        Event::Queued(Ok(())),
    );
    assert!(sent(&decision).is_empty(), "{decision:?}");
}

#[test]
fn a_done_assignment_cancels_the_restore() {
    for step in [
        RecoveryStep::CheckingDone(Pause::Paused),
        RecoveryStep::Rechecking(Grant::Update),
    ] {
        let decision = on(recovering(step), &protected(), Event::DoneChecked(Ok(true)));
        assert!(cancels_for(&decision, &EndCause::WorkDone), "{decision:?}");
    }
}

#[test]
fn a_setback_the_restore_waits_out_tries_again_logging_it_once() {
    let decision = on(
        recovering(RecoveryStep::Admitting),
        &protected(),
        Event::Admitted(Err(failure(true))),
    );
    assert_eq!(*recovery_step(&decision), RecoveryStep::SetBack);
    assert!(matches!(decision.steps[..], [Step::Log(_)]), "{decision:?}");
    assert!(
        matches!(decision.task, Slot::Set(Task::Sleep(_))),
        "{decision:?}"
    );
    let decision = on(decision.connection, &protected(), Event::Elapsed);
    assert_eq!(*recovery_step(&decision), RecoveryStep::Proving);
    let decision = on(
        decision.connection,
        &protected(),
        Event::Proven(Err(failure(true))),
    );
    assert!(decision.steps.is_empty(), "{decision:?}");
    assert_eq!(*recovery_step(&decision), RecoveryStep::SetBack);
}

#[test]
fn any_other_failure_cancels_the_restore() {
    let decision = on(
        recovering(RecoveryStep::Proving),
        &protected(),
        Event::Proven(Err(failure(false))),
    );
    let cause = EndCause::RestoreFailed {
        error: failure(false).error,
    };
    assert!(cancels_for(&decision, &cause), "{decision:?}");
}

#[test]
fn a_restore_admitted_after_recovery_was_disabled_is_cancelled() {
    let disabled = Records {
        recovery_enabled: false,
        ..protected()
    };
    let admitted = Event::Admitted(Ok(Grant::Recovery(3)));
    let decision = on(recovering(RecoveryStep::Admitting), &disabled, admitted);
    let cause = EndCause::RestoreFailed {
        error: "overload recovery was disabled while the agent waited".into(),
    };
    assert!(cancels_for(&decision, &cause), "{decision:?}");
}

#[test]
fn disabling_recovery_cancels_a_restore_that_follows_the_policy() {
    let connection = recovering(RecoveryStep::Admitting);
    assert!(connection.phase.listens().recovery_policy);
    let decision = on(connection, &protected(), Event::RecoveryDisabled);
    assert!(
        cancels_for(&decision, &EndCause::RecoveryDisabled),
        "{decision:?}"
    );
    assert!(
        !restart_at(RestartStep::Surviving)
            .phase
            .listens()
            .recovery_policy
    );
}

#[test]
fn a_requested_stop_cancels_the_restore_keeping_its_place() {
    let records = stopped_for(StopRequest::conversion());
    let decision = on(
        recovering(RecoveryStep::Admitting),
        &records,
        Event::StopAsked,
    );
    assert!(
        matches!(
            only_sent(&decision),
            Control::Stop {
                keep_place: true,
                ..
            }
        ),
        "{decision:?}"
    );
    let manual = stopped_for(StopRequest::manual());
    let decision = on(
        recovering(RecoveryStep::Admitting),
        &manual,
        Event::StopAsked,
    );
    assert!(
        matches!(
            only_sent(&decision),
            Control::Stop {
                keep_place: false,
                ..
            }
        ),
        "{decision:?}"
    );
}

#[test]
fn a_shutdown_hands_the_wait_to_the_next_daemon() {
    let shutting_down = Records {
        shutting_down: true,
        ..stopped_for(StopRequest::shutdown(EndCause::Shutdown))
    };
    let decision = on(
        recovering(RecoveryStep::Admitting),
        &shutting_down,
        Event::StopAsked,
    );
    assert!(
        matches!(only_sent(&decision), Control::Detach),
        "{decision:?}"
    );
    assert_eq!(decision.end, Some(End::Detached));
}

#[test]
fn an_exit_while_waiting_is_the_stops() {
    let decision = on(recovering(RecoveryStep::Admitting), &protected(), exit(0));
    assert!(stopped(&decision), "{decision:?}");
}

#[test]
fn a_wake_starts_the_restore_and_tries_again_while_the_agent_stops() {
    let decision = on(
        recovering(RecoveryStep::Admitting),
        &protected(),
        Event::Wake,
    );
    assert!(
        matches!(
            decision.steps[..],
            [Step::RecordInteraction, Step::WakeRestore]
        ),
        "{decision:?}"
    );
    let woken = Event::Woken { settled: false };
    let decision = on(decision.connection, &protected(), woken);
    assert!(matches!(decision.wake, Slot::Set(_)), "{decision:?}");
    assert_eq!(decision.task, Slot::Keep);
    let decision = on(decision.connection, &protected(), Event::WakeDue);
    assert!(
        matches!(decision.steps[..], [Step::WakeRestore]),
        "{decision:?}"
    );
    let decision = on(
        decision.connection,
        &protected(),
        Event::Woken { settled: true },
    );
    assert_eq!(decision.wake, Slot::Clear);
}

#[test]
fn an_unexpected_event_while_waiting_ends_the_connection() {
    for event in [Event::ChildExited, Event::Paused(PauseReport::default())] {
        let decision = on(recovering(RecoveryStep::Admitting), &protected(), event);
        assert!(matches!(decision.end, Some(End::Failed(_))), "{decision:?}");
    }
}

#[test]
fn a_restart_settles_once_the_agent_is_proven_stopped() {
    let decision = on(
        restart_at(RestartStep::Proving),
        &restarting(),
        Event::Proven(Ok(Pause::Paused)),
    );
    assert_eq!(
        decision.connection.phase,
        Phase::Waiting(Wait::Restart(RestartStep::Settling))
    );
    assert!(
        matches!(decision.steps[..], [Step::Checkpoint, Step::Settle]),
        "{decision:?}"
    );
}

#[test]
fn a_restart_resumes_in_place_or_hands_the_agent_over() {
    let in_place = Event::Settled(Ok(Settled {
        in_place: true,
        change: None,
    }));
    let decision = on(restart_at(RestartStep::Settling), &restarting(), in_place);
    assert!(
        matches!(decision.steps[..], [Step::ResumeRestarted { .. }]),
        "{decision:?}"
    );
    let elsewhere = Event::Settled(Ok(Settled {
        in_place: false,
        change: None,
    }));
    let decision = on(restart_at(RestartStep::Settling), &restarting(), elsewhere);
    assert!(
        matches!(decision.steps[..], [Step::HandOver { .. }]),
        "{decision:?}"
    );
    // The new wrapper carries the restart on, so it does not fail.
    let decision = on(
        decision.connection,
        &restarting(),
        Event::HandedOver(Ok(())),
    );
    assert!(
        cancels_for(&decision, &EndCause::RestartsElsewhere),
        "{decision:?}"
    );
    assert!(
        !decision
            .steps
            .iter()
            .any(|step| matches!(step, Step::FailRestart { .. })),
        "{decision:?}"
    );
}

#[test]
fn a_restart_whose_restore_failed_fails() {
    let decision = on(
        restart_at(RestartStep::Settling),
        &restarting(),
        Event::Settled(Err(failure(true))),
    );
    // A restart outlives no setback: it fails at once.
    assert!(
        matches!(
            &decision.steps[..],
            [Step::Log(_), Step::FailRestart { reason }, Step::Send(_)]
                if *reason == failure(true).error
        ),
        "{decision:?}"
    );
}

#[test]
fn a_requested_stop_ends_a_restart_without_failing_it_again() {
    let records = Records {
        stop: Some(StopRequest::manual()),
        ..restarting()
    };
    let decision = on(
        restart_at(RestartStep::Surviving),
        &records,
        Event::StopAsked,
    );
    assert!(
        !decision
            .steps
            .iter()
            .any(|step| matches!(step, Step::FailRestart { .. })),
        "{decision:?}"
    );
    assert_eq!(decision.connection.phase, Phase::Paused);
}

#[test]
fn a_restart_waits_for_survivors_like_a_recovery() {
    let unproven = Event::Proven(Ok(Pause::Unproven("pid 9".into())));
    let decision = on(restart_at(RestartStep::Proving), &restarting(), unproven);
    assert_eq!(
        decision.connection.phase,
        Phase::Waiting(Wait::Restart(RestartStep::Surviving))
    );
    assert!(
        matches!(decision.task, Slot::Set(Task::Sleep(_))),
        "{decision:?}"
    );
}

#[test]
fn a_result_of_an_earlier_step_does_nothing() {
    let decision = on(
        recovering(RecoveryStep::Admitting),
        &protected(),
        Event::Queued(Ok(())),
    );
    assert!(decision.steps.is_empty(), "{decision:?}");
    assert_eq!(*recovery_step(&decision), RecoveryStep::Admitting);
}
