use super::*;

#[test]
fn a_run_restored_after_a_pause_reports_its_own_memory_alone() {
    let killed = Some(ScopeMemory {
        oom_kills: 2,
        peak: 1 << 30,
    });
    // A pause's report stays for an end that reports nothing more.
    let mut paused = ReportedMemory::default();
    paused.paused(killed);
    paused.finished(None);
    assert_eq!(paused.last(), killed);
    // A restored run's end reports its own, here none, not the pause's.
    let mut restored = ReportedMemory::default();
    restored.paused(killed);
    restored.started();
    restored.finished(None);
    assert_eq!(restored.last(), None);
}

#[test]
fn a_stop_that_keeps_the_place_tells_the_wrapper_whether_it_saves_or_not() {
    let execution = ExecutionId::generate();
    let stopping = |agent| Stopping {
        execution_id: &execution,
        kind: ExecutionKind::Command,
        agent,
        recover: false,
        reattach: false,
    };
    let conversion = requested_stop(Some(StopRequest::conversion()), stopping(true));
    assert!(
        matches!(
            conversion,
            Control::Stop {
                keep_place: true,
                ..
            }
        ),
        "{conversion:?}"
    );
    let removal = StopRequest::restorable_removal().keeping_place();
    let converted = requested_stop(Some(removal), stopping(true));
    assert!(
        matches!(
            converted,
            Control::Pause {
                keep_place: true,
                removed: true,
                ..
            }
        ),
        "{converted:?}"
    );
    let manual = requested_stop(Some(StopRequest::manual()), stopping(true));
    assert!(
        matches!(
            manual,
            Control::Pause {
                keep_place: false,
                ..
            }
        ),
        "{manual:?}"
    );
    let command = requested_stop(Some(StopRequest::conversion()), stopping(false));
    assert!(
        matches!(
            command,
            Control::Stop {
                keep_place: false,
                ..
            }
        ),
        "{command:?}"
    );
}
