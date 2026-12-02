use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::space_names::SpaceSelector;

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

#[test]
fn a_copy_or_a_fork_is_not_pooled() {
    let copy = Launch {
        copy: Some(SpaceChoice::Space(SpaceSelector::id(&"s1".into()))),
        ..Launch::default()
    };
    let fork = Launch {
        fork: Some("session".into()),
        ..Launch::default()
    };
    assert!(!poolable(&copy) && !poolable(&fork));
}
