use super::*;
use shoal_protocol::agent_ends::EndCause;

/// The cause `reason` names, as this release reads it.
fn typed(reason: &str, wakes: Option<&str>) -> EndCause {
    serde_json::from_value(cause(reason, wakes)).unwrap()
}

/// Each text a release wrote converts into the cause that shows it again,
/// but the daemon's stops, which shared one cause under three texts.
#[test]
fn each_known_text_becomes_the_cause_that_shows_it() {
    let shown = |text: &str| typed(text, None).to_string();
    for (text, _) in KINDS.iter().filter(|(_, kind)| *kind != "daemon_stop") {
        assert_eq!(shown(text), *text);
    }
    for text in [
        "critical memory pressure",
        "sustained CPU overload",
        "its terminal closed",
        "its session was terminated",
        "it was killed",
        "critical memory pressure; its stop could not be recorded",
    ] {
        assert_eq!(shown(text), text);
    }
    for text in [
        "the Shoal daemon is stopping",
        "the Shoal daemon shut down",
        "the Shoal daemon stopped",
    ] {
        assert_eq!(typed(text, None), EndCause::DaemonStop);
    }
}

/// A disk space stop keeps its path, its free space and its thresholds.
#[test]
fn a_disk_space_stop_keeps_its_details() {
    let reason =
        "free disk space is below 2 GiB at /home (1.5 GiB free); all running agents stopped";
    let stop = typed(reason, Some("free disk space reaches 5 GiB"));
    assert_eq!(
        stop,
        EndCause::DiskSpace {
            path: "/home".into(),
            free_bytes: 3 << 29,
            stop_gib: 2,
            resume_gib: 5,
        }
    );
    assert_eq!(stop.to_string(), reason);
    // Without what its restore waited for, it waits for its threshold.
    let EndCause::DiskSpace { resume_gib, .. } = typed(reason, None) else {
        panic!("a disk space stop");
    };
    assert_eq!(resume_gib, 2);
}

#[test]
fn text_no_release_wrote_becomes_the_unknown_cause() {
    for text in ["memory is low", "", "system overload"] {
        assert_eq!(typed(text, None), EndCause::Unknown, "{text:?}");
    }
}

#[test]
fn a_restore_that_waited_for_an_update_or_a_retry_was_between_turns() {
    for wakes in BETWEEN_TURNS {
        assert!(between_turns(wakes), "{wakes}");
    }
    for wakes in ["system load is healthy", "the agent queue starts it"] {
        assert!(!between_turns(wakes), "{wakes}");
    }
}
