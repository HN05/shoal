//! Rules that hold for every phase, record and event.
use super::*;
use crate::control::Pause;
use crate::queue::Grant;
use proptest::{option, prelude::*, sample::select};

fn executions() -> impl Strategy<Value = Execution> {
    (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(
        |(agent, recover, reattach, hears_restore_waits)| Execution {
            kind: ExecutionKind::Command,
            agent,
            recover,
            reattach,
            hears_restore_waits,
        },
    )
}

fn asked() -> impl Strategy<Value = AskedStop> {
    select(vec![
        AskedStop::None,
        AskedStop::Saving,
        AskedStop::NotSaving,
    ])
}

fn requests() -> impl Strategy<Value = StopRequest> {
    select(vec![
        StopRequest::manual(),
        StopRequest::conversion(),
        StopRequest::restorable_removal(),
        StopRequest::shutdown(EndCause::Shutdown),
    ])
}

fn protections() -> impl Strategy<Value = Protection> {
    select(vec![
        memory(),
        crate::control::ProtectionExt::idle(EndCause::IdleSleep),
    ])
}

fn saved_stops() -> impl Strategy<Value = SavedStop> {
    select(vec![SavedStop::None, SavedStop::Handoff, SavedStop::Paused])
}

pub(super) fn records_of() -> impl Strategy<Value = Records> {
    let restart = option::of(select(vec![
        RestartState::Waiting,
        RestartState::Begun,
        RestartState::Settled,
        RestartState::Renewing,
        RestartState::Resumed,
    ]));
    (
        (option::of(requests()), option::of(protections()), restart),
        (saved_stops(), option::of(option::of(requests()))),
        (any::<bool>(), any::<bool>()),
    )
        .prop_map(
            |((stop, protection, restart), (saved, tracked), (shutting_down, recovery_enabled))| {
                Records {
                    stop,
                    protection,
                    restart,
                    saved,
                    tracked,
                    shutting_down,
                    recovery_enabled,
                    space_number: None,
                }
            },
        )
}

fn waits() -> impl Strategy<Value = Wait> {
    use RecoveryStep::*;
    let restart = select(vec![
        RestartStep::Proving,
        RestartStep::Surviving,
        RestartStep::Settling,
        RestartStep::Resuming,
        RestartStep::HandingOver,
    ])
    .prop_map(Wait::Restart);
    let recovery = (
        select(vec![
            Proving,
            CheckingDone(Pause::Paused),
            Queueing(Pause::Unproven("pid 7".into())),
            Surviving,
            Admitting,
            Rechecking(Grant::Queue),
            Resuming,
            SetBack,
        ]),
        protections(),
    )
        .prop_map(|(step, protection)| {
            Wait::Recovery(Recovery {
                protection,
                step,
                setback: None,
            })
        });
    prop_oneof![restart, recovery]
}

fn phases() -> impl Strategy<Value = Phase> {
    let stop = (asked(), any::<bool>(), any::<bool>()).prop_map(|(asked, prior, recovering)| {
        Phase::Stopping(Stop {
            asked,
            prior,
            halt: None,
            recovering,
        })
    });
    prop_oneof![
        Just(Phase::Starting),
        option::of(asked()).prop_map(|prior| Phase::Running { prior }),
        stop,
        Just(Phase::Saving),
        Just(Phase::Paused),
        waits().prop_map(Phase::Waiting),
    ]
}

/// The events these rules cover, by number, since an event holds what no
/// strategy clones.
const EVENTS: u8 = 23;

fn event(number: u8) -> Event {
    let failed = || Failure {
        error: "failed".into(),
        waits_out: number.is_multiple_of(2),
    };
    match number {
        0 => Event::StopAsked,
        1 => exit(0),
        2 => Event::Wake,
        3 => Event::ChildExited,
        4 => Event::RecoveryDisabled,
        5 => Event::Elapsed,
        6 => Event::WakeDue,
        7 => Event::Woken { settled: false },
        8 => Event::Proven(Ok(Pause::Paused)),
        9 => Event::Proven(Ok(Pause::Unproven("pid 7".into()))),
        10 => Event::Proven(Err(failed())),
        11 => Event::DoneChecked(Ok(true)),
        12 => Event::DoneChecked(Ok(false)),
        13 => Event::Queued(Ok(())),
        14 => Event::Admitted(Ok(Grant::Update)),
        15 => Event::Admitted(Err(failed())),
        16 => Event::Settled(Ok(Settled {
            in_place: number.is_multiple_of(2),
            change: None,
        })),
        17 => Event::Settled(Err(failed())),
        18 => Event::HandedOver(Ok(())),
        19 => Event::Resumed(Ok(None)),
        20 => Event::Resumed(Err(failed())),
        21 => Event::Reregistered(Err("refused".into())),
        _ => Event::WaitEnded {
            environment: Default::default(),
        },
    }
}

/// Whether the wrapper saved its agent on this connection in `phase`.
fn saved_here(phase: &Phase) -> bool {
    matches!(phase, Phase::Saving | Phase::Paused | Phase::Waiting(_))
}

/// The stop asked in `phase`, if any, and whether its wrapper reattached,
/// so it may have saved its agent before this connection.
fn asked_in(phase: &Phase) -> (AskedStop, bool) {
    match phase {
        Phase::Running { prior } => (prior.unwrap_or(AskedStop::None), prior.is_some()),
        Phase::Stopping(stop) => (stop.asked, stop.prior),
        _ => (AskedStop::None, false),
    }
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// A wrapper's exit is a stop's only once its agent was saved for one,
    /// or for a stop that saves nothing: a wrapper whose command had
    /// already exited ignores a stop and keeps its session (#4702).
    #[test]
    fn an_exit_is_a_stops_only_once_the_agent_was_saved_for_it(
        execution in executions(),
        phase in phases(),
        records in records_of(),
    ) {
        let (asked, prior) = asked_in(&phase);
        let saved = saved_here(&phase) || (prior && records.saved == SavedStop::Paused);
        let decision = decide(&execution, at(phase), &records, exit(0));
        let Some(End::Finished { stopped, .. }) = decision.end else {
            panic!("{decision:?}");
        };
        if stopped {
            prop_assert!(saved || asked == AskedStop::NotSaving, "{asked:?}");
        }
        if saved {
            prop_assert!(stopped);
        }
    }

    /// Only a running child or a waiting wrapper hears a stop: one that
    /// has not started, or stops already, hears it once it runs.
    #[test]
    fn only_a_running_or_waiting_wrapper_hears_a_stop(
        execution in executions(),
        phase in phases(),
        records in records_of(),
    ) {
        prop_assume!(!matches!(phase, Phase::Running { .. } | Phase::Waiting(_)));
        prop_assert!(!phase.listens().stops);
        let connection = at(phase);
        let decision = decide(&execution, connection.clone(), &records, Event::StopAsked);
        prop_assert!(decision.steps.is_empty(), "{decision:?}");
        prop_assert_eq!(decision.connection, connection);
    }

    /// A stop restores the agent only for an execution that recovers, or a
    /// restart, and holds back an update while it does.
    #[test]
    fn a_stop_restores_only_an_agent_that_recovers_or_restarts(
        execution in executions(),
        records in records_of(),
    ) {
        let decision = decide(&execution, running(), &records, Event::StopAsked);
        if let Phase::Stopping(stop) = &decision.connection.phase && stop.recovering {
            prop_assert!(execution.recover || records.restarting(), "{records:?}");
            prop_assert!(
                matches!(decision.steps[0], Step::Hold(Hold::TryTake)),
                "{decision:?}"
            );
        }
    }

    /// A shutdown detaches every running wrapper that reattaches, whatever
    /// its records ask.
    #[test]
    fn a_shutdown_detaches_a_wrapper_that_reattaches(
        execution in executions(),
        records in records_of(),
    ) {
        let execution = Execution { reattach: true, ..execution };
        let records = Records { shutting_down: true, ..records };
        let decision = decide(&execution, running(), &records, Event::StopAsked);
        prop_assert_eq!(decision.end, Some(End::Detached));
    }

    /// A decision that ends the wait leaves nothing of it running, and
    /// tells the wrapper unless it ends the connection.
    #[test]
    fn an_ended_wait_leaves_nothing_running_and_tells_the_wrapper(
        execution in executions(),
        wait in waits(),
        records in records_of(),
        number in 0..EVENTS,
    ) {
        let decision = decide(&execution, at(Phase::Waiting(wait)), &records, event(number));
        let phase = &decision.connection.phase;
        if !matches!(phase, Phase::Waiting(_)) && decision.end.is_none() {
            prop_assert_eq!(&decision.task, &Slot::Clear);
            prop_assert_eq!(&decision.wake, &Slot::Clear);
            let told = matches!(phase, Phase::Starting)
                || matches!(sent(&decision).last(), Some(Control::Stop { .. }));
            prop_assert!(told, "{decision:?}");
        }
    }

    /// Only the restored child's start ends a resume of the agent here, so
    /// a wrapper that ends before it fails the restore, whatever came
    /// between.
    #[test]
    fn a_resume_lasts_until_its_child_starts(
        execution in executions(),
        phase in phases(),
        records in records_of(),
        restored_record in any::<bool>(),
        number in 0..EVENTS,
    ) {
        let mut connection = at(phase);
        connection.ending.resuming = Some(Resuming { restored_record });
        let decision = decide(&execution, connection, &records, event(number));
        prop_assert!(decision.connection.resuming(), "{decision:?}");
    }

    /// A wait's step changes only for a result of that step, or for what
    /// cancels the wait.
    #[test]
    fn a_wait_ignores_results_of_other_steps(
        execution in executions(),
        wait in waits(),
        records in records_of(),
        number in 0..EVENTS,
    ) {
        let connection = at(Phase::Waiting(wait));
        let decision = decide(&execution, connection.clone(), &records, event(number));
        if decision.steps.is_empty() && decision.end.is_none() {
            prop_assert_eq!(decision.connection.phase, connection.phase);
        }
    }
}
