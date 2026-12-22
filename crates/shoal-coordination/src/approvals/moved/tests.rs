use super::left_behind;
use crate::approvals::ApprovalRequestExt as _;
use crate::approvals::{
    ApprovalRequest, DecisionStatus, MergeSpecification, Specification, Target,
};
use crate::stand_in::{Fixture, hub::Unreadable};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::config::repo::Lifetime;
use std::collections::HashMap;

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
        request("grandchild", Some("child")),
        request("child", Some("top")),
        request("child", None),
        request("child", Some(SpaceId::root().as_str())),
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

#[tokio::test]
async fn a_hub_that_cannot_give_the_spaces_above_leaves_each_request_with_its_decider() {
    let fixture = Fixture::supplying(|daemon| daemon.hub = Box::new(Unreadable)).await;
    let old = fixture.workspace("old", None).await;
    let moved = fixture.workspace("moved", None).await;
    let waiting = request(moved.id.as_str(), Some(old.id.as_str()));
    (fixture.store())
        .write(move |tx| crate::test_support::save_request(tx, &waiting))
        .await
        .unwrap();

    let passed = (fixture.coordination)
        .pass_on_moved(&*fixture.daemon, &moved.id)
        .await;

    assert!(passed.is_err());
    let kept = (fixture.store())
        .read(|db| super::super::store::list(db, None))
        .await
        .unwrap();
    assert_eq!(owners_and_deciders(&kept), [(moved.id, Some(old.id))]);
}
