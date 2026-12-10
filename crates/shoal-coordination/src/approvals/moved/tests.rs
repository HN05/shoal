use super::left_behind;
use crate::approvals::ApprovalRequestExt as _;
use crate::approvals::{
    ApprovalRequest, DecisionStatus, MergeSpecification, Specification, Target,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::repo::Lifetime;
use std::collections::HashMap;

/// A pending request of `owner` that `decider` decides, none for the user.
fn request(owner: &str, decider: Option<&str>) -> ApprovalRequest {
    ApprovalRequest {
        decider: decider.map(SpaceId::from),
        routed: true,
        ..ApprovalRequest::new(
            &SpaceId::from(owner),
            Target::Merge,
            "merge",
            Specification::Merge(MergeSpecification {
                branch: "feature".into(),
                head: "abc".into(),
                method: crate::forge::items::action::MergeMethod::Merge,
                message: None,
                push: None,
                unpushed: None,
                changed_on_both_sides: Vec::new(),
            }),
            Lifetime::Lease,
            Some("merge it"),
        )
    }
}

fn owners_and_deciders(requests: &[ApprovalRequest]) -> Vec<(SpaceId, Option<SpaceId>)> {
    (requests.iter())
        .map(|request| (request.space_id.clone(), request.decider.clone()))
        .collect()
}

/// Each space above each of `chains`' first, nearest first.
fn above(chains: &[&[&str]]) -> HashMap<SpaceId, Vec<SpaceId>> {
    (chains.iter())
        .map(|chain| {
            let ids: Vec<SpaceId> = chain.iter().copied().map(SpaceId::from).collect();
            (ids[0].clone(), ids[1..].to_vec())
        })
        .collect()
}

#[test]
fn a_request_whose_decider_the_moved_spaces_left_goes_on() {
    let above = above(&[
        &["child", "new", "top"],
        &["grandchild", "child", "new", "top"],
        &["sibling", "old", "top"],
    ]);
    let requests = vec![
        request("child", Some("old")),
        request("grandchild", Some("old")),
        // Still above the space that made it.
        request("grandchild", Some("child")),
        request("child", Some("top")),
        request("child", None),
        request("child", Some(SpaceId::root().as_str())),
        // A space that stayed.
        request("sibling", Some("old")),
    ];

    let passed = left_behind(requests, &SpaceId::from("child"), &above);

    let old = Some(SpaceId::from("old"));
    assert_eq!(
        owners_and_deciders(&passed),
        [
            (SpaceId::from("child"), old.clone()),
            (SpaceId::from("grandchild"), old)
        ]
    );
}

/// The space below the moved one runs on another machine: the spaces
/// between, on the moved space's machine, stay above it.
#[test]
fn a_request_below_the_moved_space_through_another_machine_goes_on() {
    let above = above(&[&["far", "between", "moved", "new"], &["unrelated", "old"]]);
    let requests = vec![
        request("far", Some("old")),
        request("far", Some("between")),
        request("far", Some("moved")),
        request("unrelated", Some("old")),
    ];

    let passed = left_behind(requests, &SpaceId::from("moved"), &above);

    let expected = [(SpaceId::from("far"), Some(SpaceId::from("old")))];
    assert_eq!(owners_and_deciders(&passed), expected);
}

#[test]
fn a_decided_request_stays_where_it_was_decided() {
    let decided = ApprovalRequest {
        status: DecisionStatus::Approved,
        ..request("child", Some("old"))
    };

    let passed = left_behind(
        vec![decided],
        &SpaceId::from("child"),
        &above(&[&["child", "new"]]),
    );

    assert!(passed.is_empty(), "{passed:?}");
}
