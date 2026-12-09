use std::collections::BTreeMap;

use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::rollouts::Stage;

use super::{view, why_cancelled};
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
