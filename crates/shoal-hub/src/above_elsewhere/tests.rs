use serde_json::json;
use shoal_protocol::hub::directory::Listed;

use super::*;

/// A space `id` below `parent` on `machine`.
fn on(machine: &str, id: &str, parent: Option<&str>) -> Listed {
    serde_json::from_value(json!({
        "machine": machine,
        "id": id,
        "number": 1,
        "name": id,
        "status": "working",
        "parent": parent.unwrap_or(shoal_ids::space_ids::SpaceId::ROOT),
        "reported_at": 0,
    }))
    .unwrap()
}

fn above(spaces: Vec<Listed>) -> Vec<String> {
    let directory = Directory {
        spaces,
        ..Directory::default()
    };
    let here = MemberId::from("desktop".to_owned());
    let mut above: Vec<String> = (above_elsewhere(&directory, &here).into_iter())
        .map(|id| id.to_string())
        .collect();
    above.sort();
    above
}

#[test]
fn every_space_above_one_elsewhere_counts_at_any_depth() {
    let spaces = vec![
        on("desktop", "root", None),
        on("desktop", "child", Some("root")),
        on("laptop", "grandchild", Some("child")),
    ];
    assert_eq!(above(spaces), [SpaceId::ROOT, "child", "root"]);
}

#[test]
fn spaces_above_only_this_machine_s_spaces_do_not_count() {
    let spaces = vec![
        on("desktop", "root", None),
        on("desktop", "child", Some("root")),
        on("laptop", "aside", None),
    ];
    assert_eq!(above(spaces), [SpaceId::ROOT]);
}
