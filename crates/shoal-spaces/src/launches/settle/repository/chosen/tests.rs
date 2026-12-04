use super::super::super::fixtures::{open, repository as registered};
use super::*;
use shoal_protocol::launches::settling::OriginOption;

const APP: &str = "https://forge.test/team/app.git";

fn options(here: usize, elsewhere: usize) -> RepositoryOptions {
    let here = (0..here).map(|n| registered(&format!("r{n}")));
    let elsewhere = (0..elsewhere).map(|n| OriginOption {
        url: format!("https://forge.test/team/r{n}.git"),
        name: format!("r{n}"),
        machines: vec!["desk".to_owned()],
    });
    RepositoryOptions {
        here: here.collect(),
        elsewhere: elsewhere.collect(),
    }
}

#[test]
fn an_unregistered_repository_is_offered_only_to_a_caller_that_registers() {
    let unregistered = || Found::Unregistered {
        source: "../app".into(),
        refusal: anyhow::anyhow!("no repository ../app"),
    };
    let registers = Asks {
        picks: true,
        prompts: true,
        registers: true,
    };
    let OpenChoice::Registration { source, refusal } =
        open(registration(unregistered(), registers).unwrap())
    else {
        panic!("no registration offered");
    };
    assert_eq!(
        (source.as_str(), refusal.as_str()),
        ("../app", "no repository ../app")
    );
    let scoped = Asks {
        picks: true,
        prompts: true,
        registers: false,
    };
    let error = registration(unregistered(), scoped).unwrap_err();
    assert_eq!(error.to_string(), "no repository ../app");
}

/// A start that needs a repository and has none asks for one where its
/// caller picks, and is refused naming the flag where it does not.
#[test]
fn a_missing_repository_is_picked_or_refused() {
    let missing = |picks, stays| repository(None, (true, picks, stays), options(2, 1));
    let picked = open(missing(true, false).unwrap());
    assert!(
        matches!(&picked, OpenChoice::Repository { options, elsewhere } if options.len() == 2 && elsewhere.len() == 1),
        "{picked:?}"
    );
    let refused = format!("{:#}", missing(false, false).unwrap_err());
    assert!(
        refused.contains("name the repository with --repo <repository>")
            && !refused.contains("checkout"),
        "{refused}"
    );
    // Only a start that stays here could be made in a checkout here.
    let here = format!("{:#}", missing(false, true).unwrap_err());
    assert!(here.contains("run it in a registered checkout"), "{here}");
}

/// The caller's answer names the repository in the launch, so even the
/// only one is offered.
#[test]
fn a_picking_caller_is_offered_its_only_repository() {
    let here = repository(None, (true, true, false), options(1, 0)).unwrap();
    assert!(
        matches!(&here, Step::Open(OpenChoice::Repository { options, .. }) if options.len() == 1),
        "{here:?}"
    );
    // A caller without a terminal names it, whatever there is.
    assert!(repository(None, (true, false, false), options(1, 0)).is_err());
}

#[test]
fn a_start_that_found_or_needs_no_repository_settles_it() {
    let found = Some(Chosen::Elsewhere(APP.to_owned()));
    let kept = repository(found.clone(), (true, false, false), options(0, 0)).unwrap();
    assert!(matches!(kept, Step::Settled(ref kept) if *kept == found));
    let unneeded = repository(None, (false, false, false), options(0, 0)).unwrap();
    assert!(matches!(unneeded, Step::Settled(None)));
}

/// The machine that settles the rest never looks for a repository of its
/// own: it takes the one the start found, or the origin it carries.
#[test]
fn the_machine_that_settles_the_rest_takes_the_repository_it_is_given() {
    let id: RepositoryId = "r1".into();
    assert_eq!(
        needed_repository(Some(id.clone()), true, false).unwrap(),
        Some(id)
    );
    assert_eq!(needed_repository(None, true, true).unwrap(), None);
    assert_eq!(needed_repository(None, false, false).unwrap(), None);
    let refused = needed_repository(None, true, false).unwrap_err();
    assert!(
        refused.to_string().contains("--repo <repository>"),
        "{refused}"
    );
}

#[test]
fn a_repository_only_another_machine_registers_is_found_by_its_origin() {
    let found = registration(Found::Elsewhere(APP.to_owned()), asks_nothing()).unwrap();
    assert!(matches!(found, Step::Settled(Some(Chosen::Elsewhere(url))) if url == APP));
}

fn asks_nothing() -> Asks {
    Asks {
        picks: false,
        prompts: false,
        registers: false,
    }
}
