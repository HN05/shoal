use shoal_protocol::launches::Launch;

use super::poolable;

#[test]
fn a_start_that_skips_the_queue_is_not_pooled() {
    assert!(poolable(&Launch::default()));
    let now = Launch {
        now: true,
        ..Launch::default()
    };
    assert!(!poolable(&now));
}
