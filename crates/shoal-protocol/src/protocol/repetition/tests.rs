use super::super::{AgentMethod, AlertMethod, DaemonMethod, SpaceMethod, ThreadMethod};
use super::*;

#[test]
fn reads_follows_and_waits_repeat() {
    assert!(Operation::from(DaemonMethod::Status).repeatable());
    let follow = SpaceMethod::WatchSpaceEvents {
        after: None,
        follow: true,
    };
    assert!(Operation::from(follow).repeatable());
    let wait = ThreadMethod::AwaitPost {
        space: "w".into(),
        item: 1,
        after: 3,
        key: None,
    };
    assert!(Operation::from(wait).repeatable());
}

#[test]
fn an_idempotent_change_repeats_and_another_change_does_not() {
    assert!(Operation::from(DaemonMethod::ReloadConfig).repeatable());
    let set = AgentMethod::SetProgress {
        space: "w".into(),
        change: crate::progress::ProgressChange::Status(None),
    };
    assert!(!Operation::from(set).repeatable());
}

#[test]
fn following_alerts_repeats_only_while_it_keeps_them_unread() {
    let watch = |keep_unread| AlertMethod::WatchAlerts {
        recorded_on: None,
        keep_unread,
        after: crate::alerts::AlertCursor::default(),
    };
    assert!(Operation::from(watch(true)).repeatable());
    assert!(!Operation::from(watch(false)).repeatable());
}
