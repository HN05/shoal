use super::*;

fn disk() -> Protection {
    Protection {
        cause: EndCause::DiskSpace {
            path: "/".into(),
            free_bytes: 1 << 30,
            stop_gib: 2,
            resume_gib: 5,
        },
        between_turns: false,
    }
}

#[test]
fn stopped_lines_name_the_cause_and_how_to_restore() {
    let protection = Halt::Protection { protection: disk() };
    let workspace = SpaceId::from("workspace-id");
    let number = SpaceNumber::from(7);
    let line = protection.manual_restore(&workspace, number, &ExecutionId::from("id"));
    assert!(line.contains("free disk space is below 2 GiB"), "{line}");
    assert!(line.contains("free disk space reaches 5 GiB"), "{line}");
    assert!(line.ends_with("shoal resume s7 --execution id"), "{line}");
    let stop = Halt::Pause {
        cause: EndCause::UserStop,
        removed: false,
        keep_place: false,
    };
    let line = stop.manual_restore(&workspace, number, &ExecutionId::from("id"));
    assert!(line.contains("stopped by shoal stop"), "{line}");
    assert!(line.contains("--execution id"), "{line}");
    let removal = Halt::Pause {
        cause: EndCause::Removal,
        removed: true,
        keep_place: false,
    };
    let line = removal.manual_restore(&workspace, number, &ExecutionId::from("id"));
    assert!(line.contains("shoal restore workspace-id"), "{line}");
    assert!(!line.contains("--execution"), "{line}");
}

/// A SIGKILL from outside names the OOM killer only when the agent's scope
/// counted an OOM kill.
#[test]
fn a_kill_names_the_oom_killer_once_the_scope_counted_one() {
    let memory = |oom_kills| Some(ScopeMemory { oom_kills, peak: 0 });
    let killed = Halt::killed();
    let oom = killed.killed_for_memory(memory(1)).unwrap();
    assert_eq!(oom.cause(), &EndCause::OomKill);
    assert!(killed.killed_for_memory(memory(0)).is_none());
    assert!(killed.killed_for_memory(None).is_none());
}

#[test]
fn only_the_hangup_of_a_closed_place_names_the_close() {
    let cause = |signal, closed| match Halt::closing(signal, SignalTarget::Wrapper, closed) {
        Some(Halt::Ended { cause, .. }) => cause,
        other => panic!("{other:?}"),
    };
    assert_eq!(cause(Signal::HUP, true), EndCause::PlaceClosed);
    assert!(matches!(cause(Signal::HUP, false), EndCause::Signal(_)));
    assert!(matches!(cause(Signal::TERM, true), EndCause::Signal(_)));
    let closed = Halt::closing(Signal::HUP, SignalTarget::Wrapper, true).unwrap();
    assert!(closed.closed());
    assert!(closed.session_end().is_some());
}
