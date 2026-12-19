use super::*;
use shoal_ids::space_ids::SpaceNumber;

#[test]
fn a_missing_demo_suggests_starting_it_in_the_named_workspace() {
    let refused = find(
        Vec::new(),
        "ios",
        Some(Selector::from(SpaceNumber::from(3))),
    )
    .unwrap_err();
    let message = refused.to_string();
    assert!(
        message.ends_with("start it with shoal demo start ios --workspace s3"),
        "{message}"
    );
}

#[test]
fn a_missing_demo_outside_a_named_workspace_suggests_a_plain_start() {
    let refused = find(Vec::new(), "ios", None).unwrap_err();
    let message = refused.to_string();
    assert!(
        message.ends_with("start it with shoal demo start ios"),
        "{message}"
    );
}
