use shoal_protocol::launches::Launch;

use crate::launches::placement::{PlacedIn, without_repository};

#[test]
fn a_start_without_a_repository_with_an_origin_stays_only_where_it_needs_one() {
    let orchestrate = Launch {
        mode: Some("orchestrate".into()),
        ..Launch::default()
    };
    let outside = without_repository(&orchestrate).unwrap();
    assert!(matches!(outside, PlacedIn::Outside));
    let named = Launch {
        repository: Some("app".into()),
        ..Launch::default()
    };
    assert!(matches!(
        without_repository(&named).unwrap(),
        PlacedIn::Here
    ));
}
