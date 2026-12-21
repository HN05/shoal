use super::*;
use crate::config::modes::ModeName;

fn asks(picks: bool) -> Asks {
    Asks {
        picks,
        prompts: picks,
        registers: picks,
    }
}

fn first(launch: &Launch) -> bool {
    picks_first(launch, false, asks(true), Starts::Agent).unwrap()
}

#[test]
fn a_bare_start_whose_caller_picks_picks_its_mode_first() {
    assert!(first(&Launch::default()));
}

#[test]
fn a_caller_that_does_not_pick_picks_no_mode_first() {
    let picks = |answers| picks_first(&Launch::default(), false, asks(answers), Starts::Agent);
    assert!(!picks(false).unwrap());
}

#[test]
fn a_found_repository_comes_before_the_mode() {
    let found = picks_first(&Launch::default(), true, asks(true), Starts::Agent);
    assert!(!found.unwrap());
}

#[test]
fn a_creation_picks_no_mode() {
    let created = picks_first(&Launch::default(), false, asks(true), Starts::Workspace);
    assert!(!created.unwrap());
}

#[test]
fn a_named_mode_is_not_picked() {
    let named = Launch {
        mode: Some(ModeName::PLAN),
        ..Launch::default()
    };
    assert!(!first(&named));
}

#[test]
fn arguments_that_need_a_repository_keep_it_first() {
    let issue = Launch {
        target: Some("7".parse().unwrap()),
        ..Launch::default()
    };
    assert!(!first(&issue));
    let branch = Launch {
        branch: Some("fix".into()),
        ..Launch::default()
    };
    assert!(!first(&branch));
}
