use serde_json::json;

use super::*;

fn found(number: u64, name: &str, machine: &str, relation: Option<&str>) -> FoundSpace {
    serde_json::from_value(json!({
        "id": format!("space-{number}"),
        "number": number,
        "name": name,
        "machine": machine,
        "state": "working",
        "relation": relation,
    }))
    .unwrap()
}

#[test]
fn each_space_is_a_line_of_aligned_columns_with_its_relation() {
    let spaces = [
        found(52, "Declare the follow-ups", "mini", Some("assigned")),
        found(7, "Plan it", "desktop", Some("opened")),
    ];
    assert_eq!(
        found_lines(&spaces, Palette::stdout(true)),
        [
            "s52  Declare the follow-ups  mini     working  assigned",
            "s7   Plan it                 desktop  working  opened",
        ]
    );
}

#[test]
fn a_workspace_that_holds_a_resource_has_no_relation() {
    let spaces = [found(3, "Build", "mini", None)];
    assert_eq!(
        found_lines(&spaces, Palette::stdout(true)),
        ["s3  Build  mini  working"]
    );
}

#[test]
fn a_picker_shows_the_reason_a_command_refuses_a_space_in_place_of_its_state() {
    let spaces = [
        (found(52, "Declare", "mini", Some("assigned")), None),
        (
            found(7, "Plan it", "mini", Some("opened")),
            Some("no agent session".to_owned()),
        ),
    ];
    assert_eq!(
        judged_found_lines(&spaces, Palette::stdout(true)),
        [
            "s52  Declare  mini  working           assigned",
            "s7   Plan it  mini  no agent session  opened",
        ]
    );
}
