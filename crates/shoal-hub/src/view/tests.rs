use serde_json::json;
use shoal_protocol::hub::directory::Claimed;

use super::*;

fn listed(id: &str, parent: Option<&str>) -> Listed {
    serde_json::from_value(json!({
        "machine": "laptop",
        "id": id,
        "number": 1,
        "name": id,
        "status": "working",
        "parent": parent,
        "reported_at": 0,
    }))
    .unwrap()
}

#[test]
fn a_scope_reaches_the_spaces_below_it_through_other_machines() {
    let spaces = vec![
        listed("child", Some("mine")),
        listed("grandchild", Some("child")),
        listed("elsewhere", Some("other")),
        listed("top", None),
        listed("loop", Some("loop")),
    ];
    let mut directory = Directory {
        machines: Vec::new(),
        spaces,
        conflicts: Vec::new(),
        repositories: Vec::new(),
        kept: Vec::new(),
        pooled: Vec::new(),
        claimed: Vec::new(),
    };
    within_reach(&mut directory, &[SpaceId::from("mine".to_owned())].into());
    let kept: Vec<String> = (directory.spaces.iter())
        .map(|listed| listed.space.id.to_string())
        .collect();
    assert_eq!(kept, ["child", "grandchild"]);
}

/// A claim of a space the directory places in no tree yet is kept only
/// for a space the caller reaches itself.
#[test]
fn a_caller_sees_the_claims_of_the_spaces_it_reaches() {
    let claim = |space: &str| Claimed {
        machine: MemberId::from("desk".to_owned()),
        space: SpaceId::from(space.to_owned()),
        number: None,
    };
    let mut directory = Directory {
        claimed: vec![claim("mine"), claim("other")],
        ..Directory::default()
    };
    within_reach(&mut directory, &[SpaceId::from("mine".to_owned())].into());
    let kept: Vec<String> = (directory.claimed.iter())
        .map(|claimed| claimed.space.to_string())
        .collect();
    assert_eq!(kept, ["mine"]);
}

/// A space an approval of the command let it reach is kept with the spaces
/// below it, though it runs on another machine.
#[test]
fn a_command_reaches_the_space_it_was_granted_and_those_below() {
    let spaces = vec![
        listed("granted", Some("other")),
        listed("below", Some("granted")),
        listed("sibling", Some("other")),
    ];
    let mut directory = Directory {
        spaces,
        ..Directory::default()
    };
    within_reach(
        &mut directory,
        &[SpaceId::from("granted".to_owned())].into(),
    );
    let kept: Vec<String> = (directory.spaces.iter())
        .map(|listed| listed.space.id.to_string())
        .collect();
    assert_eq!(kept, ["granted", "below"]);
}

#[test]
fn a_scope_reaches_through_pooled_spaces_on_both_sides() {
    let mut directory = Directory {
        machines: Vec::new(),
        spaces: vec![listed("running", Some("pooled-child"))],
        conflicts: Vec::new(),
        repositories: Vec::new(),
        kept: Vec::new(),
        pooled: vec![
            listed("pooled-parent", Some("mine")),
            listed("pooled-child", Some("pooled-parent")),
        ],
        claimed: Vec::new(),
    };
    within_reach(&mut directory, &[SpaceId::from("mine".to_owned())].into());
    let ids = |listed: &[Listed]| -> Vec<String> {
        listed
            .iter()
            .map(|listed| listed.space.id.to_string())
            .collect()
    };
    assert_eq!(ids(&directory.pooled), ["pooled-parent", "pooled-child"]);
    assert_eq!(ids(&directory.spaces), ["running"]);
}

#[test]
fn a_scope_sees_only_the_conflicts_over_the_spaces_it_reaches() {
    let conflict = |space: &str| -> shoal_protocol::hub::directory::Conflict {
        serde_json::from_value(json!({
            "space": space, "name": space, "owner": "laptop", "copy": "desk", "since": 0,
        }))
        .unwrap()
    };
    let mut directory = Directory {
        machines: Vec::new(),
        spaces: vec![listed("child", Some("mine")), listed("other", None)],
        conflicts: vec![conflict("mine"), conflict("child"), conflict("other")],
        repositories: Vec::new(),
        kept: Vec::new(),
        pooled: vec![
            listed("pooled-child", Some("child")),
            listed("pooled-other", Some("other")),
        ],
        claimed: Vec::new(),
    };
    let reached = [SpaceId::from("mine".to_owned())].into();
    within_reach(&mut directory, &reached);
    let kept: Vec<String> = (directory.conflicts.iter())
        .map(|conflict| conflict.space.to_string())
        .collect();
    assert_eq!(kept, ["mine", "child"]);
    let pooled: Vec<String> = (directory.pooled.iter())
        .map(|listed| listed.space.id.to_string())
        .collect();
    assert_eq!(
        pooled,
        ["pooled-child"],
        "a pooled space is reached through its parent"
    );
}

/// The spaces another machine lists that a caller answers yes for: those
/// below its own space or a space its command was granted, that granted
/// space among them, and every one where it takes every space.
#[test]
fn a_caller_answers_for_the_spaces_below_its_own_and_its_granted_ones() {
    let directory = Directory {
        spaces: vec![
            listed("child", Some("mine")),
            listed("granted", None),
            listed("below-granted", Some("granted")),
            listed("aside", None),
        ],
        ..Directory::default()
    };
    let reached: HashSet<SpaceId> = ["mine", "granted"]
        .into_iter()
        .map(|id| SpaceId::from(id.to_owned()))
        .collect();
    let mut answered: Vec<String> = (reached_in(&directory, Some(&reached)).iter())
        .map(SpaceId::to_string)
        .collect();
    answered.sort();
    assert_eq!(answered, ["below-granted", "child", "granted"]);
    assert_eq!(reached_in(&directory, None).len(), 4);
}
