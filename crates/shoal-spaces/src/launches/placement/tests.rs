use std::path::PathBuf;

use shoal_protocol::launches::{Carried, CarriedCopy, Launch, Setup, SpaceChoice};
use shoal_protocol::space_names::SpaceSelector;

use crate::launches::placement::{PlacedIn, placeable, without_repository};
use crate::scope::Caller;

/// A launch whose agent runs in the caller's terminal.
fn here() -> Launch {
    Launch {
        here: true,
        ..Launch::default()
    }
}

#[test]
fn the_users_start_is_placed_whether_its_agent_runs_detached_or_in_its_terminal() {
    assert!(placeable(&Launch::default(), Caller::root()));
    assert!(placeable(&here(), Caller::root()));
}

#[test]
fn a_start_whose_caller_cannot_attach_elsewhere_stays_here() {
    let needs_this_machine = Launch {
        needs_this_machine: true,
        ..here()
    };
    assert!(!placeable(&needs_this_machine, Caller::root()));
    let process = Caller::of_space("s1".into());
    assert!(!placeable(&here(), &process));
    // A space's process starts detached children anywhere.
    assert!(placeable(&Launch::default(), &process));
}

#[test]
fn a_start_that_needs_this_machine_stays_here_whoever_runs_its_agent() {
    let space = || SpaceChoice::Space(SpaceSelector::id(&"s1".into()));
    let needs_this_machine = [
        Launch {
            machine: Some("desk".into()),
            ..here()
        },
        Launch {
            forwarded: Some(Carried::default()),
            ..here()
        },
        Launch {
            in_workspace: Some(SpaceChoice::Current),
            ..here()
        },
        Launch {
            copy: Some(space()),
            ..here()
        },
        Launch {
            carried_copy: Some(CarriedCopy {
                files: "0123456789abcdef0123456789abcdef01234567".into(),
                name: "copy".into(),
            }),
            ..here()
        },
        Launch {
            fork: Some("session".into()),
            ..here()
        },
        Launch {
            path: Some(PathBuf::from("/tmp/tree")),
            ..here()
        },
        Launch {
            setup: Some(Setup::Repository),
            ..here()
        },
        Launch {
            blockers: vec!["7".into()],
            ..here()
        },
    ];
    for launch in needs_this_machine {
        assert!(!placeable(&launch, Caller::root()), "{launch:#?}");
        let detached = Launch {
            here: false,
            ..launch
        };
        assert!(!placeable(&detached, Caller::root()), "{detached:#?}");
    }
}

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
