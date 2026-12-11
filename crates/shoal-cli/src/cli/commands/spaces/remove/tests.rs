use serde_json::json;

use super::*;

fn child(id: &str) -> SpaceRef {
    serde_json::from_value(json!({"id": id, "name": id})).unwrap()
}

#[test]
fn every_space_below_is_listed_and_only_restorable_ones_are_promised_back() {
    let disposable = [SpaceId::from("review".to_owned())];
    let mixed = children_loss(&[child("review"), child("fix")], &disposable, false);
    let mixed = mixed.expect("spaces below are listed");
    assert!(
        mixed.contains("brings each back: fix;") && mixed.ends_with("no record to restore: review"),
        "{mixed}"
    );
    let only = children_loss(&[child("review")], &disposable, false).expect("listed");
    assert!(
        !only.contains("shoal restore") && only.ends_with(": review"),
        "{only}"
    );
    assert_eq!(children_loss(&[], &[], false), None);
}

#[test]
fn below_a_disposable_space_only_the_spaces_that_count_are_listed() {
    let disposable = [SpaceId::from("review".to_owned())];
    assert_eq!(children_loss(&[child("review")], &disposable, true), None);
    let line = children_loss(&[child("review"), child("fix")], &disposable, true);
    let line = line.expect("a space that counts is listed");
    assert!(line.ends_with("brings each back: fix"), "{line}");
}
