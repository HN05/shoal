use super::*;
use shoal_protocol::launches::ItemChoice;

#[test]
fn a_start_on_an_issue_number_takes_only_modes_in_a_repository() {
    let positional = Launch {
        target: Some("37".parse().unwrap()),
        ..Launch::default()
    };
    let flagged = Launch {
        issue: Some(ItemChoice::Named("37".parse().unwrap())),
        ..Launch::default()
    };
    for launch in [positional, flagged] {
        assert_eq!(fit(&launch).unwrap().repository, Some(true), "{launch:?}");
    }
    assert_eq!(fit(&Launch::default()).unwrap().repository, None);
}

#[test]
fn a_numbered_issue_blocker_takes_a_mode_in_a_repository_with_or_without_a_worktree() {
    let blocked = |blocker: &str| Launch {
        blockers: vec![blocker.into()],
        ..Launch::default()
    };
    let numbered = fit(&blocked("i41")).unwrap();
    assert_eq!((numbered.worktree, numbered.repository), (None, Some(true)));
    let url = fit(&blocked("https://forge.example/o/r/issues/41")).unwrap();
    assert_eq!((url.worktree, url.repository), (None, None));
}
