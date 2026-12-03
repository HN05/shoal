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
    let protection = Halt::Protection {
        recover: false,
        protection: disk(),
    };
    let workspace = SpaceId::from("workspace-id");
    let number = SpaceNumber::from(7);
    let line = protection.manual_restore(&workspace, number, &ExecutionId::from("id"));
    assert!(line.contains("free disk space is below 2 GiB"), "{line}");
    assert!(line.contains("free disk space reaches 5 GiB"), "{line}");
    assert!(line.ends_with("shoal resume 7 --execution id"), "{line}");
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

#[test]
fn only_an_ended_session_or_shutdown_of_an_agent_that_restores_unattended_queues_its_restore() {
    let recovery = |automatic| recovery::Recovery {
        narrowing: Default::default(),
        mode: "worker".into(),
        model: Default::default(),
        agent: "claude".into(),
        command: vec![],
        automatic,
        handoff_delivered: false,
        proxy: None,
    };
    let closed = Halt::ended_by(libc::SIGHUP, SignalTarget::Wrapper).unwrap();
    assert!(matches!(
        restorer(&recovery(true), &closed, false, &Default::default()),
        Restorer::Queue(env) if env.contains_key(crate::env::OUTPUT)
    ));
    // A restore that needs the user's choice waits for `shoal resume`.
    assert!(matches!(
        restorer(&recovery(false), &closed, false, &Default::default()),
        Restorer::User
    ));
    let shutdown = Halt::Shutdown {
        cause: EndCause::Shutdown,
    };
    assert!(matches!(
        restorer(&recovery(true), &shutdown, false, &Default::default()),
        Restorer::Queue(_)
    ));
    assert!(matches!(
        restorer(&recovery(false), &shutdown, false, &Default::default()),
        Restorer::User
    ));
    let stop = Halt::Pause {
        cause: EndCause::UserStop,
        removed: false,
        keep_place: false,
    };
    assert!(matches!(
        restorer(&recovery(true), &stop, false, &Default::default()),
        Restorer::User
    ));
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
