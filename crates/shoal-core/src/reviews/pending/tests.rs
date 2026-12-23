use super::*;

fn pending(workspace: &str) -> Review {
    serde_json::from_value(serde_json::json!({
        "id": 1, "number": 1, "workspace_id": workspace, "workspace": workspace,
        "target": {"kind": "workspace"}, "author": {"by": "user"},
        "state": "pending", "created_at": 0,
    }))
    .unwrap()
}

#[test]
fn a_bare_submit_takes_the_space_it_runs_in_when_it_reviews_it_or_approves() {
    let here = SpaceId::from("here");
    // A pending review of the space it runs in is the one it submits.
    assert!(submits_here(&[pending("here")], &here, false));
    // An approval with nothing pending starts the review it submits there.
    assert!(submits_here(&[], &here, true));
    assert!(!submits_here(&[], &here, false));
    // A pending review elsewhere is the caller's only one, which it submits.
    assert!(!submits_here(&[pending("other")], &here, true));
}

#[test]
fn a_bare_cancel_takes_the_only_pending_review_and_refuses_several() {
    assert_eq!(only_pending(&[]).unwrap(), None);
    let only = only_pending(&[pending("fix")]).unwrap();
    assert_eq!(only, Some(SpaceSelector::Id(SpaceId::from("fix"))));
    let several = only_pending(&[pending("fix"), pending("docs")]).unwrap_err();
    assert!(several.to_string().contains("fix"), "{several}");
}
