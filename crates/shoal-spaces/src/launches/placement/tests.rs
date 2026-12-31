use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::placement::snapshot::CallerOnly;

use crate::launches::placement::{PlacedIn, caller_only, without_repository};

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

#[test]
fn a_start_uses_the_callers_machine_only_for_what_exists_there_alone() {
    assert_eq!(caller_only(&Launch::default()), Vec::new());
    let issue = Launch {
        repository: Some("app".into()),
        mode: Some("plan".into()),
        ..Launch::default()
    };
    assert_eq!(caller_only(&issue), Vec::new());
    let copy_of_parent = Launch {
        copy: Some(SpaceChoice::Current),
        fork_from: Some(SpaceChoice::Current),
        ..Launch::default()
    };
    assert_eq!(
        caller_only(&copy_of_parent),
        vec![CallerOnly::Worktree, CallerOnly::Fork]
    );
    let stacked = Launch {
        base: Some("fix-login".into()),
        reads: vec!["3".parse().unwrap()],
        ..Launch::default()
    };
    // The worktrees it reads are on their home and its replicas.
    assert_eq!(caller_only(&stacked), vec![CallerOnly::Base]);
}
