use serde_json::json;
use shoal_protocol::hub::directory::Listed;

use super::*;

fn listed(id: &str, parent: Option<&str>) -> Listed {
    serde_json::from_value(json!({
        "machine": "laptop",
        "id": id,
        "number": 1,
        "name": id,
        "status": "working",
        "parent": parent.unwrap_or(shoal_ids::space_ids::SpaceId::ROOT),
        "reported_at": 0,
    }))
    .unwrap()
}

fn chain(spaces: Vec<Listed>, first: &str) -> Vec<String> {
    let directory = Directory {
        spaces,
        ..Directory::default()
    };
    (chain_from(&directory, SpaceId::from(first.to_owned())).into_iter())
        .map(|id| id.to_string())
        .collect()
}

#[test]
fn the_spaces_above_go_on_through_the_directory_to_the_top() {
    let spaces = vec![
        listed("coordinator", Some("top")),
        listed("top", None),
        listed("aside", Some("top")),
    ];
    assert_eq!(
        chain(spaces, "coordinator"),
        ["coordinator", "top", SpaceId::ROOT]
    );
}

#[test]
fn the_spaces_above_stop_at_one_the_directory_does_not_list() {
    assert_eq!(chain(Vec::new(), "gone"), ["gone"]);
    let spaces = vec![listed("parent", Some("unlisted"))];
    assert_eq!(chain(spaces, "parent"), ["parent", "unlisted"]);
}

#[test]
fn the_spaces_above_end_on_a_cycle() {
    let spaces = vec![listed("one", Some("two")), listed("two", Some("one"))];
    assert_eq!(chain(spaces, "one").len(), 3);
}

/// A space `id` below `parent` on `machine`, whose fields `fields` sets.
fn on(machine: &str, id: &str, parent: Option<&str>, fields: serde_json::Value) -> Listed {
    let mut listed = json!({
        "machine": machine,
        "id": id,
        "number": 1,
        "name": id,
        "status": "working",
        "parent": parent.unwrap_or(shoal_ids::space_ids::SpaceId::ROOT),
        "reported_at": 0,
    });
    (listed.as_object_mut().unwrap()).extend(fields.as_object().unwrap().clone());
    serde_json::from_value(listed).unwrap()
}

fn awaits(spaces: Vec<Listed>, root: &str) -> bool {
    let directory = Directory {
        spaces,
        ..Directory::default()
    };
    let here = MemberId::from("desktop".to_owned());
    awaits_below(&directory, &here, &SpaceId::from(root.to_owned()))
}

#[test]
fn a_working_space_below_elsewhere_counts_at_any_depth() {
    let spaces = vec![
        on("desktop", "root", None, json!({})),
        on("laptop", "child", Some("root"), json!({})),
        on(
            "laptop",
            "grandchild",
            Some("child"),
            json!({"works": true}),
        ),
    ];
    assert!(awaits(spaces, "root"));
}

#[test]
fn a_space_here_below_a_space_elsewhere_counts() {
    let spaces = vec![
        on("laptop", "child", Some("root"), json!({})),
        on(
            "desktop",
            "grandchild",
            Some("child"),
            json!({"works": true}),
        ),
    ];
    assert!(awaits(spaces, "root"));
}

#[test]
fn idle_spaces_this_machines_own_tree_and_unrelated_spaces_do_not_count() {
    let idle = vec![on("laptop", "child", Some("root"), json!({}))];
    assert!(!awaits(idle, "root"));
    let here = vec![on("desktop", "child", Some("root"), json!({"works": true}))];
    assert!(!awaits(here, "root"));
    let aside = vec![
        on("laptop", "root", None, json!({"works": true})),
        on("laptop", "aside", None, json!({"works": true})),
    ];
    assert!(!awaits(aside, "root"));
}

#[test]
fn awaited_activity_below_elsewhere_counts_while_no_agent_takes_it_first() {
    let awaiting = json!({"awaits_activity": true});
    let passed_up = vec![
        on("laptop", "child", Some("root"), json!({})),
        on("laptop", "grandchild", Some("child"), awaiting.clone()),
    ];
    assert!(awaits(passed_up, "root"));
    let taken = vec![
        on("laptop", "child", Some("root"), json!({"own_agent": true})),
        on("laptop", "grandchild", Some("child"), awaiting.clone()),
    ];
    assert!(!awaits(taken, "root"));
    // A saved agent of its own keeps the activity, though none runs.
    let own = json!({"awaits_activity": true, "own_agent": true});
    assert!(!awaits(
        vec![on("laptop", "child", Some("root"), own)],
        "root"
    ));
}

#[test]
fn another_machine_s_job_below_the_system_space_takes_no_children() {
    let directory = Directory {
        spaces: vec![listed("job", Some(SpaceId::SYSTEM)), listed("chat", None)],
        ..Directory::default()
    };
    let job = SpaceId::from("job");
    let refused = ensure_not_machine_work(&directory, &job, "job").unwrap_err();
    let refused = format!("{refused:#}");
    assert!(refused.contains("starts no spaces"), "{refused}");
    let chat = SpaceId::from("chat");
    assert!(ensure_not_machine_work(&directory, &chat, "chat").is_ok());
}

#[test]
fn another_machine_s_task_space_takes_no_children() {
    let chat = listed("notes", None);
    assert!(parent_takes_children(&chat.space).is_ok());
    let task = on("laptop", "seed", None, json!({"task": "seed_build"}));
    let refusal = format!("{:#}", parent_takes_children(&task.space).unwrap_err());
    assert!(refusal.contains("seed build"), "{refusal}");
}

#[test]
fn a_space_a_move_carries_takes_no_children() {
    assert!(takes_children(ListStatus::Ready));
    assert!(!takes_children(ListStatus::Moving));
}

/// A workspace shown blocked while its preparation waits has no worktree
/// yet, unlike one whose progress records a blocker.
#[test]
fn a_preparation_waiting_for_blockers_takes_no_children() {
    assert!(takes_children(ListStatus::Blocked));
    assert!(!takes_children(ListStatus::PreparationBlocked));
}

#[test]
fn a_pooled_space_is_capped_by_the_nearest_space_above_a_machine_runs() {
    let pooled = |id: &str, parent: Option<&str>| {
        let mut listed = listed(id, parent);
        listed.space.pooled = true;
        listed
    };
    let directory = Directory {
        spaces: vec![listed("lead", None), listed("running", Some("inner"))],
        pooled: vec![
            pooled("outer", Some("lead")),
            pooled("inner", Some("outer")),
            pooled("top", None),
        ],
        ..Directory::default()
    };
    let capping_id = |id: &str| {
        capping(&directory, &SpaceId::from(id.to_owned())).map(|listed| listed.space.id.to_string())
    };
    assert_eq!(capping_id("inner").as_deref(), Some("lead"));
    assert_eq!(capping_id("running").as_deref(), Some("running"));
    assert_eq!(
        capping_id("top"),
        None,
        "a top-level pooled space has no cap above"
    );
}
