use super::*;
use shoal_protocol::agent_ends::{EndingSignal, Load, SignalTarget};

const RESTORES: Paused = Paused {
    restores: true,
    wrapper_known: true,
};

fn memory() -> EndCause {
    EndCause::Pressure {
        load: Load::Memory,
        reading: None,
    }
}

fn protection(recover: bool) -> Halt {
    Halt::Protection {
        recover,
        cause: memory(),
    }
}

fn end(signal: EndingSignal) -> SessionEnd {
    SessionEnd {
        signal,
        reached: SignalTarget::Agent,
    }
}

fn ending(signal: EndingSignal) -> Ending {
    Ending {
        end: end(signal),
        closed: false,
    }
}

fn ended(signal: EndingSignal) -> Halt {
    Halt::Ended {
        ending: ending(signal),
        oom_kills: 0,
    }
}

#[test]
fn the_wrapper_restores_an_agent_protection_stopped_to_restore() {
    let saving = decide(&protection(true), RESTORES);
    assert_eq!(saving.restorer, Restorer::Wrapper);
    assert_eq!(saving.cause, Some(memory()));
}

#[test]
fn protection_without_recovery_leaves_the_agent_to_the_user() {
    assert_eq!(
        decide(&protection(false), RESTORES).restorer,
        Restorer::User
    );
}

#[test]
fn an_agent_without_a_restore_command_waits_for_the_user_whatever_stopped_it() {
    let paused = Paused {
        restores: false,
        ..RESTORES
    };
    let halts = [
        protection(true),
        ended(EndingSignal::Hangup),
        Halt::Shutdown {
            cause: EndCause::Shutdown,
        },
    ];
    for halt in halts {
        assert_eq!(decide(&halt, paused).restorer, Restorer::User, "{halt:?}");
    }
}

#[test]
fn the_queue_restores_a_sleeping_agent_its_wrapper_cannot() {
    let sleep = Halt::Protection {
        recover: false,
        cause: EndCause::IdleSleep,
    };
    let paused = Paused {
        restores: false,
        ..RESTORES
    };
    assert_eq!(decide(&sleep, paused).restorer, Restorer::Queue);
    assert_eq!(decide(&sleep, RESTORES).restorer, Restorer::User);
}

#[test]
fn an_unknown_wrapper_cannot_wait_to_restore_its_agent() {
    let paused = Paused {
        wrapper_known: false,
        ..RESTORES
    };
    assert_eq!(decide(&protection(true), paused).restorer, Restorer::User);
}

#[test]
fn the_queue_restores_an_agent_whose_session_ended_or_whose_system_shut_down() {
    let halts = [
        ended(EndingSignal::Hangup),
        ended(EndingSignal::Kill),
        Halt::Shutdown {
            cause: EndCause::Shutdown,
        },
    ];
    for halt in halts {
        assert_eq!(
            decide(&halt, RESTORES).restorer,
            Restorer::Queue,
            "{halt:?}"
        );
    }
}

#[test]
fn a_place_the_user_closed_leaves_its_agent_to_the_user() {
    let closed = Ending {
        closed: true,
        ..ending(EndingSignal::Hangup)
    };
    let halt = Halt::reported(Some(&protection(true)), Some(closed), 0);
    let saving = decide(&halt, RESTORES);
    assert_eq!(saving.restorer, Restorer::User);
    assert_eq!(saving.cause, Some(EndCause::PlaceClosed));
}

#[test]
fn a_requested_pause_leaves_the_agent_to_the_user() {
    let halt = Halt::Pause {
        cause: Some(EndCause::UserStop),
    };
    let saving = decide(&halt, RESTORES);
    assert_eq!(saving.restorer, Restorer::User);
    assert_eq!(saving.cause, Some(EndCause::UserStop));
}

#[test]
fn a_signal_that_ended_the_session_outranks_the_stop_the_daemon_sent() {
    let halt = Halt::reported(Some(&protection(true)), Some(ending(EndingSignal::Kill)), 1);
    assert_eq!(
        halt,
        Halt::Ended {
            ending: ending(EndingSignal::Kill),
            oom_kills: 1,
        }
    );
    assert_eq!(decide(&halt, RESTORES).cause, Some(EndCause::OomKill));
}

#[test]
fn a_kill_without_a_counted_oom_kill_names_the_signal() {
    let saving = decide(&ended(EndingSignal::Kill), RESTORES);
    assert_eq!(
        saving.cause,
        Some(EndCause::Signal(end(EndingSignal::Kill)))
    );
}

#[test]
fn a_pause_without_a_recorded_stop_keeps_the_agent_for_the_user() {
    let halt = Halt::reported(None, None, 0);
    assert_eq!(halt, Halt::Pause { cause: None });
    assert_eq!(decide(&halt, RESTORES).cause, None);
}

#[test]
fn a_shutdown_pause_is_a_shutdown_and_a_plain_stop_saves_nothing() {
    let shutdown = Control::Pause {
        cause: EndCause::Shutdown,
        removed: false,
        shutdown: true,
        keep_place: false,
    };
    assert_eq!(
        Halt::sent(&shutdown),
        Some(Halt::Shutdown {
            cause: EndCause::Shutdown
        })
    );
    let stop = Control::Stop {
        cause: Some(EndCause::UserStop),
        removed: false,
        keep_place: false,
    };
    assert_eq!(Halt::sent(&stop), None);
}

/// Any halt, as the daemon sends one or a signal ends a session.
fn halts() -> impl proptest::strategy::Strategy<Value = Halt> {
    use proptest::{option, prelude::*, sample::select};
    let cause = || select(shoal_protocol::test_support::end_causes::samples());
    let signal = prop_oneof![
        Just(EndingSignal::Hangup),
        Just(EndingSignal::Terminate),
        Just(EndingSignal::Kill),
    ];
    prop_oneof![
        (any::<bool>(), cause()).prop_map(|(recover, cause)| Halt::Protection { recover, cause }),
        option::of(cause()).prop_map(|cause| Halt::Pause { cause }),
        cause().prop_map(|cause| Halt::Shutdown { cause }),
        (signal, 0..3u64, any::<bool>()).prop_map(|(signal, oom_kills, closed)| Halt::Ended {
            ending: Ending {
                end: end(signal),
                closed,
            },
            oom_kills,
        }),
    ]
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// Only an agent's waiting wrapper restores one protection stopped to
    /// restore, only the agent queue one a signal or shutdown ended without
    /// the user closing its place or one put to sleep that only a launch
    /// restores, and nothing but the user one that needs the user.
    #[test]
    fn each_restorer_takes_only_the_agents_it_can_restore(
        halt in halts(),
        restores in proptest::prelude::any::<bool>(),
        wrapper_known in proptest::prelude::any::<bool>(),
    ) {
        let restorer = decide(&halt, Paused { restores, wrapper_known }).restorer;
        let waits = matches!(halt, Halt::Protection { recover: true, .. });
        let closed = matches!(halt, Halt::Ended { ending: Ending { closed: true, .. }, .. });
        let ended = matches!(halt, Halt::Ended { .. } | Halt::Shutdown { .. }) && !closed;
        proptest::prop_assert_eq!(
            restorer == Restorer::Wrapper,
            waits && restores && wrapper_known
        );
        let asleep = matches!(halt, Halt::Protection { cause: EndCause::IdleSleep, .. });
        proptest::prop_assert_eq!(
            restorer == Restorer::Queue,
            (ended && restores) || (asleep && !restores)
        );
    }
}
