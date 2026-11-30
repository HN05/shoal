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
