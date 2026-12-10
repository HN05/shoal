use serde_json::json;

use super::*;

fn child(id: &str) -> SpaceRef {
    serde_json::from_value(json!({"id": id, "name": id})).unwrap()
}

#[test]
fn every_space_below_is_listed_a_disposable_one_too() {
    let children = [child("review"), child("fix")];
    let disposable = [SpaceId::from("review".to_owned())];
    let line = children_loss(&children, &disposable, false).expect("spaces below are listed");
    assert!(line.ends_with("review (disposable), fix"), "{line}");
    assert_eq!(children_loss(&[], &[], false), None);
}

#[test]
fn below_a_disposable_space_only_the_spaces_that_count_are_listed() {
    let disposable = [SpaceId::from("review".to_owned())];
    assert_eq!(children_loss(&[child("review")], &disposable, true), None);
    let line = children_loss(&[child("review"), child("fix")], &disposable, true);
    let line = line.expect("a space that counts is listed");
    assert!(line.ends_with(": fix"), "{line}");
}
