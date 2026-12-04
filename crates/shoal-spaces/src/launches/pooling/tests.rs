use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::space_names::SpaceSelector;

use super::{poolable, pooled_name};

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

/// A name reads as the request sent it, so a pooled start checks it as the
/// creation of a space here would.
#[test]
fn a_pooled_start_refuses_a_name_no_space_takes() {
    for name in ["", "two\nlines", "\u{1b}[31mred"] {
        let launch = Launch {
            name: Some(serde_json::from_value(serde_json::json!(name)).unwrap()),
            ..Launch::default()
        };
        assert!(pooled_name(&launch, None).is_err(), "{name:?}");
    }
    let named = Launch {
        name: Some("named".parse().unwrap()),
        ..Launch::default()
    };
    assert_eq!(pooled_name(&named, None).unwrap().as_str(), "named");
}
