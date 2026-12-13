use shoal_selectors::Selector;
use std::collections::HashMap;

use serde_json::json;
use shoal_protocol::model::Offer;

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
        input: crate::cli::args::pull_input("21").unwrap(),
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
        message.starts_with("pr21 ") && message.contains("s52, s60"),
        "{message}"
    );
}

fn id(number: u64) -> SpaceId {
    SpaceId::from(format!("space-{number}"))
}

#[test]
fn the_picker_leaves_out_spaces_without_what_the_command_acts_on_and_lists_refused_ones_last() {
    let judged = HashMap::from([
        (
            id(52),
            Offer::Refused {
                reason: "no agent session".into(),
            },
        ),
        (id(60), Offer::Lacking),
        (id(61), Offer::Accepted),
    ]);
    let spaces = vec![found(52), found(60), found(61), found(70)];
    let offered = offered(spaces, &Offers::new(judged, None), false);
    let numbers: Vec<String> = (offered.iter())
        .map(|(space, _)| Selector::from(space.number).to_string())
        .collect();
    assert_eq!(numbers, ["s61", "s70", "s52"]);
    let refusals: Vec<Option<&str>> = (offered.iter())
        .map(|(_, refusal)| refusal.as_deref())
        .collect();
    assert_eq!(refusals, [None, None, Some("no agent session")]);
}

#[test]
fn the_picker_offers_each_space_by_its_id() {
    let spaces = [(found(52), None), (found(60), Some("busy".to_owned()))];
    let entries = entries(&spaces, Palette::stderr(true));
    let ids: Vec<&str> = entries.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["space-52", "space-60"]);
}

#[test]
fn a_command_that_acts_here_is_offered_only_the_spaces_this_machine_judged() {
    let judged = HashMap::from([(id(52), Offer::Accepted)]);
    let offered = offered(vec![found(52), found(60)], &Offers::new(judged, None), true);
    let numbers: Vec<String> = (offered.iter())
        .map(|(space, _)| Selector::from(space.number).to_string())
        .collect();
    assert_eq!(numbers, ["s52"]);
}

#[test]
fn before_a_picker_only_the_spaces_named_by_number_are_checked() {
    let named = |text: &str| Target::Named(SpaceSelector::parse(text).unwrap());
    let targets = [
        named("999"),
        named("-"),
        named("0b7f5f3e-8a43-4f53-9b0e-55b7c6a2a7f1"),
        Target::Item(pr(), Choice::Pick(vec![found(52), found(60)])),
    ];
    assert!(targets.iter().any(Target::picks));
    assert_eq!(numbers(&targets), [SpaceSelector::parse("999").unwrap()]);
}

#[test]
fn a_command_without_a_request_picks_among_the_spaces_it_lists() {
    let mut targets = [Target::Item(pr(), Choice::Pick(vec![found(52), found(60)]))];
    keep_among(&mut targets, &[id(60)]).unwrap();
    let [Target::Item(_, Choice::Pick(kept))] = &targets else {
        panic!("the target no longer picks");
    };
    assert_eq!(*kept, [found(60)]);
}

#[test]
fn a_target_the_command_takes_none_of_is_refused_before_any_picker() {
    let mut targets = [
        Target::Item(pr(), Choice::Pick(vec![found(52), found(53)])),
        Target::Item(pr(), Choice::Pick(vec![found(60), found(61)])),
    ];
    let error = keep_among(&mut targets, &[id(52), id(53)]).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("pr21"), "{message}");
}

#[test]
fn every_target_is_judged_before_a_picker_opens_for_any() {
    let judged = HashMap::from([(id(52), Offer::Accepted), (id(53), Offer::Accepted)]);
    let targets = vec![
        Target::Item(pr(), Choice::Pick(vec![found(52), found(53)])),
        Target::Item(pr(), Choice::Pick(vec![found(60), found(61)])),
    ];
    let error = judge(targets, &Offers::new(judged, None), true).unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("pr21") && message.contains("no eligible space"),
        "{message}"
    );
}

#[test]
fn a_target_with_one_space_is_judged_beside_one_that_picks() {
    let judged = HashMap::from([(id(52), Offer::Accepted), (id(53), Offer::Accepted)]);
    let targets = vec![
        Target::Item(pr(), Choice::Pick(vec![found(52), found(53)])),
        Target::Item(pr(), Choice::One(id(60))),
    ];
    assert!(judge(targets, &Offers::new(judged, None), true).is_err());
    let mut targets = [
        Target::Item(pr(), Choice::Pick(vec![found(52), found(53)])),
        Target::Item(pr(), Choice::One(id(60))),
    ];
    assert!(keep_among(&mut targets, &[id(52), id(53)]).is_err());
}

#[test]
fn a_space_named_by_number_is_judged_beside_a_target_that_picks() {
    let judged = HashMap::from([(id(52), Offer::Accepted), (id(53), Offer::Accepted)]);
    let targets = vec![
        Target::Item(pr(), Choice::Pick(vec![found(52), found(53)])),
        Target::Numbered(SpaceNumber::new(60), id(60)),
    ];
    let error = judge(targets, &Offers::new(judged, None), true).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("space s60"), "{message}");
}

#[tokio::test]
async fn a_numbered_target_selects_the_space_it_was_checked_as() {
    let home = tempfile::tempdir().unwrap();
    let ctx = Context::new(
        crate::paths::Paths::for_test(home.path()),
        Default::default(),
        true,
    );
    let numbered = LookedUp(Target::Numbered(SpaceNumber::new(60), id(60)));
    assert_eq!(
        numbered.selected(&ctx).await.unwrap(),
        SpaceSelector::Id(id(60))
    );
}

/// A command's item is ambiguous only among the spaces it may act on, so
/// one it controls is selected among others the caller only reads.
#[test]
fn an_item_selects_among_only_the_spaces_the_command_takes() {
    let offers = Offers::new(
        HashMap::from([(id(52), Offer::Accepted), (id(60), Offer::Lacking)]),
        None,
    );
    let taken = taken_among(&pr(), vec![found(52), found(60)], &offers, false).unwrap();
    assert_eq!(taken, [found(52)]);
    let none = Offers::new(HashMap::from([(id(52), Offer::Lacking)]), None);
    assert!(taken_among(&pr(), vec![found(52)], &none, false).is_err());
}

fn set_of(number: &[u64]) -> Target {
    let Ok(shoal_selectors::Query::Set(set)) = "s:done".parse() else {
        panic!("s:done is a set");
    };
    let members = (number.iter())
        .map(|number| space_sets::Member {
            id: id(*number),
            line: format!("s{number}"),
        })
        .collect();
    Target::Set(SetSpaces { set, members })
}

#[test]
fn a_set_keeps_only_the_spaces_the_command_takes() {
    let mut targets = [set_of(&[52, 60])];
    assert!(targets.iter().any(Target::chooses));
    keep_among(&mut targets, &[id(60)]).unwrap();
    let [Target::Set(set)] = &targets else {
        panic!("the target is no longer a set");
    };
    let kept: Vec<&SpaceId> = set.members.iter().map(|member| &member.id).collect();
    assert_eq!(kept, [&id(60)]);
    let mut none = [set_of(&[52])];
    let message = format!("{:#}", keep_among(&mut none, &[id(60)]).unwrap_err());
    assert!(message.contains("s:done matches no"), "{message}");
}

#[test]
fn a_set_is_judged_with_the_targets_beside_it_before_any_confirmation() {
    let refused = Offer::Refused {
        reason: "outside your control".into(),
    };
    let judged = HashMap::from([(id(52), Offer::Accepted), (id(42), refused.clone())]);
    let targets = vec![
        set_of(&[52, 60]),
        Target::Numbered(SpaceNumber::new(42), id(42)),
    ];
    let error = judge(targets, &Offers::new(judged, None), false).unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("s42") && message.contains("outside your control"),
        "{message}"
    );

    let judged = HashMap::from([(id(52), Offer::Lacking), (id(60), refused)]);
    let error = judge(vec![set_of(&[52, 60])], &Offers::new(judged, None), false).unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("s60: outside your control"), "{message}");

    let judged = HashMap::from([(id(52), Offer::Lacking), (id(60), Offer::Accepted)]);
    let judged = judge(vec![set_of(&[52, 60])], &Offers::new(judged, None), false).unwrap();
    let [Target::Set(set)] = judged.as_slice() else {
        panic!("the set stays a set");
    };
    let kept: Vec<&SpaceId> = set.members.iter().map(|member| &member.id).collect();
    assert_eq!(kept, [&id(60)]);
}

#[test]
fn a_space_named_by_id_beside_a_set_is_judged_before_any_confirmation() {
    let refused = Offer::Refused {
        reason: "outside your control".into(),
    };
    let judged = HashMap::from([(id(52), Offer::Accepted), (id(42), refused)]);
    let targets = vec![set_of(&[52]), Target::Named(SpaceSelector::Id(id(42)))];
    let error = judge(targets, &Offers::new(judged, None), false).unwrap_err();
    let message = format!("{error:#}");
    assert!(
        message.contains("space-42") && message.contains("outside your control"),
        "{message}"
    );
    // One no daemon judged, such as a removed space's, is left to the command.
    let targets = vec![set_of(&[52]), Target::Named(SpaceSelector::Id(id(70)))];
    let judged = HashMap::from([(id(52), Offer::Accepted)]);
    assert!(judge(targets, &Offers::new(judged, None), false).is_ok());
}
