use std::collections::BTreeMap;

use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::rollouts::Stage;

use super::{End, HubRollout};
use crate::time::UnixTime;

pub(super) fn rollouts() -> Vec<HubRollout> {
    let hub = MemberId::from("hub".to_owned());
    let laptop = MemberId::from("laptop".to_owned());
    let staging = HubRollout {
        target: "1.4.0".into(),
        schema: None,
        started_at: UnixTime::from_seconds(1),
        hub: hub.clone(),
        machines: BTreeMap::from([(hub.clone(), Stage::Staging)]),
        end: None,
    };
    let switched = HubRollout {
        target: "1.4.0".into(),
        schema: Some(512),
        started_at: UnixTime::from_seconds(1),
        hub: hub.clone(),
        machines: BTreeMap::from([
            (hub.clone(), Stage::Staged),
            (laptop.clone(), Stage::Upgrade),
            (
                MemberId::from("desk".to_owned()),
                Stage::Failed {
                    error: "download failed".into(),
                },
            ),
            (
                MemberId::from("server".to_owned()),
                Stage::WontFollow {
                    why: "[machine] auto_update is off here".into(),
                },
            ),
        ]),
        end: Some(End::Switch),
    };
    let following = HubRollout {
        target: "1.4.0".into(),
        schema: Some(512),
        started_at: UnixTime::from_seconds(1),
        hub: hub.clone(),
        machines: BTreeMap::from([
            (hub.clone(), Stage::Runs),
            (laptop.clone(), Stage::Runs),
            (MemberId::from("desk".to_owned()), Stage::Staged),
        ]),
        end: Some(End::Switched {
            at: UnixTime::from_seconds(3),
        }),
    };
    let cancelled = HubRollout {
        target: "1.3.0".into(),
        schema: Some(500),
        started_at: UnixTime::from_seconds(2),
        hub: hub.clone(),
        machines: BTreeMap::from([
            (hub, Stage::Staged),
            (laptop.clone(), Stage::CantRead { state: 510 }),
        ]),
        end: Some(End::Cancelled {
            member: laptop,
            stage: Stage::CantRead { state: 510 },
        }),
    };
    vec![staging, switched, following, cancelled]
}
