use super::*;
use crate::config::modes::ModeName;
use shoal_protocol::launches::Setup;

fn asks(picks: bool) -> Asks {
    Asks {
        picks,
        prompts: picks,
        registers: picks,
    }
}

/// A bare start's caller picks its mode before any repository.
fn first(launch: &Launch) -> bool {
    picks_first(launch, false, asks(true), Starts::Agent).unwrap()
}

#[test]
fn a_bare_start_whose_caller_picks_picks_its_mode_first() {
    assert!(first(&Launch::default()));
}

/// A caller without a picker takes the default mode as before, so the
/// repository step reads that mode.
#[test]
fn a_caller_that_does_not_pick_picks_no_mode_first() {
    let picks = |answers| picks_first(&Launch::default(), false, asks(answers), Starts::Agent);
    assert!(!picks(false).unwrap());
}

/// A repository found from the arguments, spaces, parent or directory keeps
/// its step first, so the mode picker offers its modes.
#[test]
fn a_found_repository_comes_before_the_mode() {
    let found = picks_first(&Launch::default(), true, asks(true), Starts::Agent);
    assert!(!found.unwrap());
}

/// A creation takes the worker's mode, which needs a repository.
#[test]
fn a_creation_picks_no_mode() {
    let created = picks_first(&Launch::default(), false, asks(true), Starts::Workspace);
    assert!(!created.unwrap());
}

#[test]
fn a_named_or_setup_mode_is_not_picked() {
    let named = Launch {
        mode: Some(ModeName::PLAN),
        ..Launch::default()
    };
    assert!(!first(&named));
    let setup = Launch {
        setup: Some(Setup::Config),
        ..Launch::default()
    };
    assert!(!first(&setup));
}

/// Arguments that call for a repository need one whatever the mode, so the
/// mode waits for the repository's modes.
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
