use serde_json::json;
use shoal_protocol::hub::directory::Listed;

use super::*;

fn listed(id: &str, parent: Option<&str>) -> Listed {
    serde_json::from_value(json!({
        "machine": "laptop", "id": id, "number": 1, "name": id, "kind": "chat",
        "status": "working", "parent": parent, "reported_at": 0,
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
    assert_eq!(chain(spaces, "coordinator"), ["coordinator", "top"]);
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

/// A space `id` below `parent` on `machine`, which works there as
/// `stoppable` says.
fn on(machine: &str, id: &str, parent: Option<&str>, stoppable: bool) -> Listed {
    serde_json::from_value(json!({
        "machine": machine, "id": id, "number": 1, "name": id, "kind": "chat",
        "status": "working", "parent": parent, "reported_at": 0,
        "stoppable": stoppable,
    }))
    .unwrap()
}

fn works(spaces: Vec<Listed>, root: &str) -> bool {
    let directory = Directory {
        spaces,
        ..Directory::default()
    };
    let here = MemberId::from("desktop".to_owned());
    works_below(&directory, &here, &SpaceId::from(root.to_owned()))
}

#[test]
fn work_below_elsewhere_counts_a_working_space_at_any_depth() {
    let spaces = vec![
        on("desktop", "root", None, false),
        on("laptop", "child", Some("root"), false),
        on("laptop", "grandchild", Some("child"), true),
    ];
    assert!(works(spaces, "root"));
}

#[test]
fn work_below_elsewhere_leaves_out_idle_spaces_this_machine_and_the_root() {
    let idle = vec![on("laptop", "child", Some("root"), false)];
    assert!(!works(idle, "root"));
    let here = vec![on("desktop", "child", Some("root"), true)];
    assert!(!works(here, "root"));
    let aside = vec![
        on("laptop", "root", None, true),
        on("laptop", "aside", None, true),
    ];
    assert!(!works(aside, "root"));
}
