use super::*;

#[test]
fn a_watch_tells_of_every_change_unless_it_names_some() {
    let every = WatchedChanges::default();
    assert!(every.is_every());
    let some: WatchedChanges = serde_json::from_str(r#"["removed", "added"]"#).unwrap();
    assert!(some.tells(WatchedChange::Added) && !some.tells(WatchedChange::Changed));
    assert_eq!(some.to_string(), "added, removed");
}

#[test]
fn a_watch_that_tells_of_nothing_is_no_watch() {
    assert!(serde_json::from_str::<WatchedChanges>("[]").is_err());
}
