use super::left_behind;
use crate::approvals::ApprovalRequestExt as _;
use crate::approvals::{
    ApprovalRequest, DecisionStatus, MergeSpecification, Specification, Target,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::repo::Lifetime;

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

#[test]
fn a_request_whose_decider_the_moved_spaces_left_goes_on() {
    let moved = ["child", "grandchild"].map(SpaceId::from);
    let above = ["new", "top"].map(SpaceId::from);
    let requests = vec![
        request("child", Some("old")),
        request("grandchild", Some("old")),
        // Still above the space that made it.
        request("grandchild", Some("child")),
        request("child", Some("top")),
        request("child", None),
        // A space that stayed.
        request("sibling", Some("old")),
    ];

    let passed = left_behind(requests, &moved, &above);

    let old = Some(SpaceId::from("old"));
    assert_eq!(
        owners_and_deciders(&passed),
        [(moved[0].clone(), old.clone()), (moved[1].clone(), old)]
    );
}

#[test]
fn a_decided_request_stays_where_it_was_decided() {
    let decided = ApprovalRequest {
        status: DecisionStatus::Approved,
        ..request("child", Some("old"))
    };

    let passed = left_behind(vec![decided], &[SpaceId::from("child")], &[]);

    assert!(passed.is_empty(), "{passed:?}");
}
