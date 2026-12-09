use std::collections::BTreeMap;

use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::rollouts::Stage;

use shoal_core::update::Target;

use super::{asked, unreadable, view, why_cancelled};
use crate::rollouts::record::End;
use crate::{rollouts::record::HubRollout, time::UnixTime};

#[test]
fn the_view_lists_the_hub_first_then_the_machines_by_name() {
    let hub = MemberId::from("zz-hub".to_owned());
    let rollout = HubRollout {
        target: "1.1.0".into(),
        schema: Some(10),
        started_at: UnixTime::from_seconds(1),
        hub: hub.clone(),
        machines: BTreeMap::from([
            (MemberId::from("b".to_owned()), Stage::Staged),
            (hub, Stage::Staged),
            (MemberId::from("a".to_owned()), Stage::Upgrade),
        ]),
        end: None,
    };

    let view = view(&rollout, ToString::to_string);

    let names: Vec<_> = (view.machines.iter())
        .map(|machine| (machine.name.as_str(), machine.hub))
        .collect();
    assert_eq!(names, [("zz-hub", true), ("a", false), ("b", false)]);
}

#[test]
fn a_cancelled_rollout_names_the_state_too_new_for_its_release() {
    let why = why_cancelled("laptop", "1.1.0", &Stage::CantRead { state: 11 });

    assert!(why.contains("laptop keeps state at version 11"), "{why}");
}

#[test]
fn the_latest_release_asks_for_a_rollout_only_once_it_is_newer() {
    let fresh = ("1.0.0", None);
    assert_eq!(
        asked(&Target::Latest, "1.1.0", fresh).unwrap(),
        Some("1.1.0")
    );
    assert_eq!(asked(&Target::Latest, "1.0.0", fresh).unwrap(), None);
    let running = Target::Exact("1.0.0".into());
    assert_eq!(asked(&running, "1.0.0", fresh).unwrap(), Some("1.0.0"));
}

#[test]
fn only_naming_a_cancelled_release_rolls_it_out_again() {
    let cancelled = ("1.0.0", Some("1.1.0"));
    assert_eq!(asked(&Target::Latest, "1.1.0", cancelled).unwrap(), None);
    assert_eq!(
        asked(&Target::Latest, "1.2.0", cancelled).unwrap(),
        Some("1.2.0")
    );
    let named = Target::Exact("1.1.0".into());
    assert_eq!(asked(&named, "1.1.0", cancelled).unwrap(), Some("1.1.0"));
}

#[test]
fn only_a_machine_that_cannot_read_the_release_keeps_it_from_the_hourly_check() {
    let hub = MemberId::from("hub".to_owned());
    let laptop = MemberId::from("laptop".to_owned());
    let ended = |member: &MemberId, stage: Stage| HubRollout {
        target: "1.1.0".into(),
        schema: Some(10),
        started_at: UnixTime::from_seconds(1),
        hub: hub.clone(),
        machines: BTreeMap::from([(member.clone(), stage.clone())]),
        end: Some(End::Cancelled {
            member: member.clone(),
            stage,
        }),
    };

    let unread = ended(&laptop, Stage::CantRead { state: 11 });
    let failed = ended(
        &hub,
        Stage::Failed {
            error: "download failed".into(),
        },
    );

    assert_eq!(unreadable(Some(&unread)), Some("1.1.0"));
    assert_eq!(unreadable(Some(&failed)), None);
    assert_eq!(unreadable(None), None);
}
