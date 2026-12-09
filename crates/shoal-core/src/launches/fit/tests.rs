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
fn a_numbered_item_blocker_takes_a_mode_in_a_repository_with_or_without_a_worktree() {
    let blocked = |blocker: &str| Launch {
        blockers: vec![blocker.into()],
        ..Launch::default()
    };
    for numbered in ["i41", "pr41", "ci41"] {
        let fitted = fit(&blocked(numbered)).unwrap();
        assert_eq!(
            (fitted.worktree, fitted.repository),
            (None, Some(true)),
            "{numbered}"
        );
    }
    // One of another repository resolves to its URL before the launch.
    let owned = fit(&blocked("r3/pr41")).unwrap();
    assert_eq!(owned.repository, None);
    let url = fit(&blocked("https://forge.example/o/r/issues/41")).unwrap();
    assert_eq!((url.worktree, url.repository), (None, None));
}

#[test]
fn a_start_that_names_a_branch_takes_only_modes_on_a_branch() {
    let on_pr = Launch {
        target: Some("https://forge.example/o/r/pulls/8".parse().unwrap()),
        ..Launch::default()
    };
    assert_eq!(fit(&on_pr).unwrap().branch, Some(true));
    let on_issue = Launch {
        target: Some("37".parse().unwrap()),
        ..Launch::default()
    };
    assert_eq!(fit(&on_issue).unwrap().branch, Some(true));
    let at_base = Launch {
        base: Some("v1.2".into()),
        ..Launch::default()
    };
    assert_eq!(fit(&at_base).unwrap().branch, None);
}
