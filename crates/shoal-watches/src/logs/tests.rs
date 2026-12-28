use super::*;

#[test]
fn a_watch_of_a_log_leaves_out_what_its_own_alert_may_cause() {
    let log = Follow::LOG.kinds();
    for kind in [
        EventKind::AlertSent,
        EventKind::AgentStarted,
        EventKind::AgentStopped,
        EventKind::AgentState,
        EventKind::CommandRan,
        EventKind::GateDecided,
    ] {
        assert!(!log.contains(&kind), "{kind:?} would wake it again");
        assert!(!Follow::WORK.kinds().contains(&kind), "{kind:?}");
    }
    assert!(log.contains(&EventKind::JobEnded), "{log:?}");
    let work = Follow::WORK.kinds();
    assert!(!work.contains(&EventKind::JobEnded), "{work:?}");
    assert!(work.contains(&EventKind::Linked), "{work:?}");
    assert!(work.contains(&EventKind::Moved), "{work:?}");
}

#[test]
fn a_watch_of_a_space_that_watches_leaves_out_how_its_turns_end() {
    for follow in [Follow::WORK, Follow::LOG] {
        let (all, woken) = (follow.kinds(), follow.without_turns().kinds());
        let left_out: Vec<_> = (all.into_iter())
            .filter(|kind| !woken.contains(kind))
            .collect();
        for kind in [
            EventKind::AgentExited,
            EventKind::WakeFailed,
            EventKind::RestoreFailed,
        ] {
            assert!(left_out.contains(&kind), "{kind:?}");
        }
        assert_eq!(left_out.len(), 3, "{left_out:?}");
    }
}
