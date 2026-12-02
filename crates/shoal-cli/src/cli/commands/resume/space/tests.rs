use shoal_protocol::launches::LaunchSource;

use crate::env::Launch;

#[test]
fn a_restore_without_a_queue_entry_is_the_users() {
    assert_eq!(
        super::restore_source(&Launch::default()),
        Some(LaunchSource::Manual)
    );
}

/// A restore the queue started for an admitted entry is not the user's:
/// its queuing decided whether it counts.
#[test]
fn a_restore_the_queue_started_is_not_the_users() {
    let launch = Launch::default().in_slot_of("entry".to_owned().into());
    assert_eq!(super::restore_source(&launch), None);
}
