use super::*;

#[test]
fn an_unblocked_space_restores_its_agent_whatever_its_alerts() {
    for waking_alert in [false, true] {
        let restore = BlockedRestore::decide(false, waking_alert);
        assert_eq!(restore, BlockedRestore::Unblocked);
        assert!(restore.due());
    }
}

#[test]
fn a_waking_alert_restores_an_agent_whose_space_is_still_blocked() {
    let restore = BlockedRestore::decide(true, true);
    assert_eq!(restore, BlockedRestore::Alerted);
    assert!(restore.due());
}

#[test]
fn a_blocked_space_without_a_waking_alert_keeps_its_agent_stopped() {
    let restore = BlockedRestore::decide(true, false);
    assert_eq!(restore, BlockedRestore::Waiting);
    assert!(!restore.due());
}
