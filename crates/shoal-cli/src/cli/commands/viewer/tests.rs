use super::*;

fn entry() -> QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": "q1",
        "kind": "launch",
        "repository_id": "repo",
        "name": "ui",
        "agent": "claude",
        "issue_title": null,
        "state": "starting",
        "position": null,
        "created_at": 0,
        "space_id": "ui",
    }))
    .unwrap()
}

/// A session viewed in the space `ui`, following the start of `entry` when
/// given.
fn viewed(started: Option<QueueEntry>) -> Viewed {
    let viewer = Viewer {
        started: started.map(Box::new),
        ..Viewer::default()
    };
    Viewed::Session {
        space: "ui".into(),
        viewer,
    }
}

fn chosen() -> Reported {
    let place = serde_json::from_value(serde_json::json!({"host": "tmux", "place": "%7"}));
    Reported {
        chosen: Some(ChosenSession {
            name: "shoal-ui".into(),
            place: place.unwrap(),
        }),
        left_open: false,
    }
}

fn viewer(viewed: &Viewed) -> &Viewer {
    match viewed {
        Viewed::Session { viewer, .. } => viewer,
        Viewed::Demo { .. } => panic!("not a session"),
    }
}

#[test]
fn a_lost_link_before_a_session_is_chosen_follows_the_start_again() {
    let mut following = viewed(Some(entry()));
    let label = following.again(&Reported::default(), "fedora").unwrap();
    assert_eq!(label, "ui");
    // It asks the same way again, still following the start.
    let asked = viewer(&following);
    assert!(asked.again.is_none() && asked.started.is_some());

    let mut plain = viewed(None);
    let lost = plain.again(&Reported::default(), "fedora").unwrap_err();
    let lost = format!("{lost:#}");
    assert!(lost.contains("before it chose a session"), "{lost}");
}

#[test]
fn a_lost_link_once_a_session_is_chosen_returns_to_its_place() {
    let mut following = viewed(Some(entry()));
    let label = following.again(&chosen(), "fedora").unwrap();
    assert_eq!(label, "shoal-ui");
    let place = viewer(&following)
        .again
        .as_ref()
        .map(|place| place.place.as_deref());
    assert_eq!(place, Some(Some("%7")));
}

fn demo() -> Viewed {
    Viewed::Demo {
        space: "ui".into(),
        name: "tui".into(),
        terminal: Terminal::default(),
    }
}

#[test]
fn an_attach_resumes_only_once_it_has_a_session_to_return_to() {
    let mut plain = viewed(None);
    assert_eq!(plain.resume_point(), None);
    plain.again(&chosen(), "fedora").unwrap();
    let place = chosen().chosen.unwrap().place;
    assert_eq!(plain.resume_point(), Some(View::Session { place }));
}

#[test]
fn a_start_resumes_by_following_its_entry_until_it_chose_a_session() {
    let mut following = viewed(Some(entry()));
    let entry = Box::new(entry());
    assert_eq!(following.resume_point(), Some(View::Started { entry }));
    following.again(&chosen(), "fedora").unwrap();
    let place = chosen().chosen.unwrap().place;
    assert_eq!(following.resume_point(), Some(View::Session { place }));
}

#[test]
fn a_demo_resumes_as_its_demo() {
    let name = "tui".to_owned();
    assert_eq!(demo().resume_point(), Some(View::Demo { name }));
}

#[test]
fn a_resumed_session_returns_to_its_place_after_another_lost_link() {
    let place = chosen().chosen.unwrap().place;
    let mut resumed = Viewed::Session {
        space: "ui".into(),
        viewer: Viewer {
            again: Some(place.clone()),
            ..Viewer::default()
        },
    };
    let label = resumed.again(&Reported::default(), "fedora").unwrap();
    assert_eq!(label, "the session");
    assert_eq!(resumed.resume_point(), Some(View::Session { place }));
}

#[test]
fn the_installed_release_reads_the_view_back_from_its_arguments() {
    use clap::Parser as _;
    let again = ViewedAgain {
        space: "ui".into(),
        machine: "fedora".into(),
        view: View::Demo { name: "tui".into() },
    };
    let arguments = resume_arguments(Path::new("/state"), &again);
    let cli = crate::cli::Cli::try_parse_from(std::iter::once("shoal".into()).chain(arguments));
    let cli = cli.unwrap();
    assert_eq!(cli.state_dir.as_deref(), Some(Path::new("/state")));
    let Some(crate::cli::Command::Sessions(crate::cli::args::sessions::SessionsCommand::Attach(
        args,
    ))) = cli.command
    else {
        panic!("not an attach: {:?}", cli.command);
    };
    assert_eq!(args.resume, Some(again));
}
