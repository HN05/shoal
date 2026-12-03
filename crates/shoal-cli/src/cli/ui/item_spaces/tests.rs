use serde_json::json;

use super::*;
use crate::forge::items::link::ItemKind;

fn found(number: u64) -> FoundSpace {
    serde_json::from_value(json!({
        "id": format!("space-{number}"),
        "number": number,
        "name": format!("Space {number}"),
        "machine": "mini",
        "state": "working",
        "relation": "assigned",
    }))
    .unwrap()
}

fn pr() -> SpaceItem {
    SpaceItem {
        kind: ItemKind::Pr,
        input: "21".parse().unwrap(),
    }
}

#[test]
fn the_only_space_found_is_selected_without_a_terminal_too() {
    for interactive in [false, true] {
        assert_eq!(
            choice(&pr(), vec![found(52)], interactive).unwrap(),
            Choice::One(SpaceId::from("space-52".to_owned()))
        );
    }
}

#[test]
fn several_spaces_found_open_a_picker_of_only_those_on_a_terminal() {
    let spaces = vec![found(52), found(60)];
    assert_eq!(
        choice(&pr(), spaces.clone(), true).unwrap(),
        Choice::Pick(spaces)
    );
}

#[test]
fn several_spaces_found_without_a_terminal_are_refused_naming_each() {
    let error = choice(&pr(), vec![found(52), found(60)], false).unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("PR 21") && message.contains("52, 60"),
        "{message}"
    );
}

#[test]
fn the_picker_offers_each_space_by_its_id() {
    let entries = entries(&[found(52), found(60)], Palette::stderr(true));
    let ids: Vec<&str> = entries.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["space-52", "space-60"]);
}
