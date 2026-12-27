use shoal_protocol::time::UnixTime;

use super::*;

fn watch(path: &str) -> SavedWatch {
    SavedWatch {
        id: shoal_ids::watch_ids::WatchId::from("watch".to_owned()),
        space: Some("s12".parse().unwrap()),
        path: Path::parse_all(path).unwrap().remove(0),
        on: WatchedChanges::default(),
        state: WatchState::Active,
        members: Some(1),
        pending: 0,
        unread: Vec::new(),
        created_at: UnixTime::from_seconds(1),
    }
}

#[test]
fn each_watch_shows_what_it_tells_of_and_what_waits() {
    let suspended = SavedWatch {
        on: serde_json::from_str(r#"["added", "removed"]"#).unwrap(),
        state: WatchState::Suspended,
        members: Some(3),
        pending: 2,
        ..watch("s21/pr")
    };
    let unread = SavedWatch {
        space: None,
        members: None,
        unread: vec!["m2 is offline".into()],
        ..watch("m:offline")
    };
    assert_eq!(
        lines(
            &[watch("r1/pr42"), suspended, unread],
            Palette::stdout(true)
        ),
        [
            "r1/pr42    every change    active     1 entity                         for s12",
            "s21/pr     added, removed  suspended  3 entities    2 changes pending  for s12",
            "m:offline  every change    active     not read yet",
            "m:offline could not read: m2 is offline",
        ]
    );
}

#[test]
fn a_space_without_watches_says_so() {
    assert_eq!(lines(&[], Palette::stdout(true)), ["No saved watches"]);
}
