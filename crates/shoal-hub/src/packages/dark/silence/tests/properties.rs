//! Rules the lags of a silent member's spaces keep for every input.
use std::collections::BTreeMap;

use proptest::{option, prelude::*};
use shoal_core::test_support::properties::config;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::dark::Lagging;

use super::super::{Unsent, lagging};
use crate::time::UnixTime;

fn time() -> impl Strategy<Value = UnixTime> {
    (0..10_000_i64).prop_map(UnixTime::from_seconds)
}

/// The spaces listed on a member, each with the lag its last report gave,
/// none for a space it reported current, and an unknown lag as `Some(None)`.
fn listed() -> impl Strategy<Value = BTreeMap<String, Option<Option<UnixTime>>>> {
    let id = (0..8_u8).prop_map(|n| format!("space{n}"));
    proptest::collection::btree_map(id, option::of(option::of(time())), 0..6)
}

fn split(listed: &BTreeMap<String, Option<Option<UnixTime>>>) -> (Vec<Lagging>, Vec<SpaceId>) {
    let reported = (listed.iter())
        .filter_map(|(id, lag)| {
            let since = (*lag)?;
            Some(Lagging {
                space: SpaceId::from(id.clone()),
                since,
            })
        })
        .collect();
    let spaces = (listed.keys())
        .map(|id| SpaceId::from(id.clone()))
        .collect();
    (reported, spaces)
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn a_restart_s_silence_keeps_what_the_member_reported(listed in listed()) {
        let (reported, spaces) = split(&listed);
        prop_assert_eq!(lagging(reported.clone(), spaces, Unsent::Reported), reported);
    }

    #[test]
    fn a_refused_member_s_spaces_lag_from_no_later_than_either_bound(
        listed in listed(),
        unsent in option::of(time()),
    ) {
        let (reported, spaces) = split(&listed);
        let lags = lagging(reported, spaces.clone(), Unsent::Since(unsent));
        let lagged: Vec<SpaceId> = lags.iter().map(|lag| lag.space.clone()).collect();
        prop_assert_eq!(lagged, spaces, "every listed space lags");
        for lag in &lags {
            let reported = listed[lag.space.as_str()];
            let unknown = unsent.is_none() || reported == Some(None);
            prop_assert_eq!(lag.since.is_none(), unknown, "{:?}", lag);
            if let Some(since) = lag.since {
                prop_assert!(Some(since) <= unsent, "{:?} after {:?}", lag, unsent);
                if let Some(Some(reported)) = reported {
                    prop_assert!(since <= reported, "{:?} after {:?}", lag, reported);
                }
            }
        }
    }
}
