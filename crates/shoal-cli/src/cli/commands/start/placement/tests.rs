use super::attaches;

#[test]
fn a_start_placed_elsewhere_attaches_only_when_it_skips_that_machines_queue() {
    assert!(!attaches(false, true));
    assert!(attaches(true, true));
    // One that stays here runs in the caller once the queue starts it.
    assert!(attaches(false, false));
}
