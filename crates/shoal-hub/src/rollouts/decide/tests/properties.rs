//! Rules the rollout's decisions hold for every input.
use std::time::Duration;

use proptest::{collection, prelude::*};
use shoal_core::test_support::properties::config;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::rollouts::Stage;

use super::super::*;

fn machine() -> impl Strategy<Value = MemberId> {
    prop_oneof![Just("hub"), Just("laptop"), Just("desk")]
        .prop_map(|id| MemberId::from(id.to_owned()))
}

fn stage() -> impl Strategy<Value = Stage> {
    prop_oneof![
        Just(Stage::Staging),
        Just(Stage::Staged),
        Just(Stage::Upgrade),
        Just(Stage::Failed {
            error: "download failed".into()
        }),
        Just(Stage::WontFollow {
            why: "a development build".into()
        }),
        (0..20i64).prop_map(|state| Stage::CantRead { state }),
    ]
}

fn end() -> impl Strategy<Value = Option<End>> {
    prop_oneof![
        Just(None),
        Just(Some(End::Switch)),
        (machine(), stage()).prop_map(|(member, stage)| Some(End::Cancelled { member, stage })),
    ]
}

fn version() -> impl Strategy<Value = String> {
    prop_oneof![Just("1.0.0"), Just("1.1.0"), Just("1.2.0")].prop_map(str::to_owned)
}

fn rollout() -> impl Strategy<Value = HubRollout> {
    (
        version(),
        proptest::option::of(0..20i64),
        collection::btree_map(machine(), stage(), 0..3),
        end(),
    )
        .prop_map(|(target, schema, machines, end)| HubRollout {
            target,
            schema,
            started_at: UnixTime::from_seconds(1_000),
            hub: MemberId::from("hub".to_owned()),
            machines,
            end,
        })
}

fn connected() -> impl Strategy<Value = Vec<MemberId>> {
    collection::btree_set(machine(), 0..3).prop_map(|members| {
        (members.into_iter())
            .filter(|member| member.as_str() != "hub")
            .collect()
    })
}

/// The rollout recorded once `decision` applied to `before`.
fn applied(before: Option<&HubRollout>, decision: &Decision) -> Option<HubRollout> {
    match &decision.record {
        Change::Keep => before.cloned(),
        Change::Put(after) => Some(after.clone()),
        Change::Delete => None,
    }
}

proptest! {
    #![proptest_config(config())]

    /// A report for another release than the rollout's changes nothing.
    #[test]
    fn a_stale_report_changes_nothing(
        rollout in rollout(),
        (member, version, stage) in (machine(), version(), stage()),
        connected in connected(),
        minutes in 0..60u64,
    ) {
        prop_assume!(version != rollout.target);
        let hub = rollout.hub.clone();
        let at = Moment { hub: &hub, connected: &connected, now: rollout.started_at + Duration::from_secs(minutes * 60) };

        let decision = reported(Some(&rollout), (&member, &version, stage), at);

        prop_assert_eq!(decision, Decision::keep());
    }

    /// No decision switches while a machine the rollout counts cannot read
    /// its release's state, nor before the hub staged it.
    #[test]
    fn the_hub_switches_only_to_a_release_it_staged_and_every_machine_reads(
        rollout in rollout(),
        (member, stage) in (machine(), stage()),
        connected in connected(),
        minutes in 0..60u64,
    ) {
        // A machine's report that it cannot read the release ends the
        // stage, so no stage under way holds one.
        let unreadable = |rollout: &HubRollout| {
            (rollout.machines.values()).any(|stage| matches!(stage, Stage::CantRead { .. }))
        };
        prop_assume!(rollout.end.is_some() || !unreadable(&rollout));
        let hub = rollout.hub.clone();
        let at = Moment { hub: &hub, connected: &connected, now: rollout.started_at + Duration::from_secs(minutes * 60) };
        let target = rollout.target.clone();
        for decision in [
            reported(Some(&rollout), (&member, &target, stage.clone()), at),
            tick(Some(&rollout), at),
        ] {
            let switched = decision.steps.contains(&Step::Switch);
            let after = applied(Some(&rollout), &decision);
            let Some(after) = after.filter(|_| switched) else { continue };
            prop_assert_eq!(after.machines.get(&hub), Some(&Stage::Staged));
            prop_assert!(!unreadable(&after), "{after:?}");
        }
    }

    /// Deciding the same report twice decides nothing more the second time.
    #[test]
    fn a_repeated_report_adds_no_steps(
        rollout in rollout(),
        (member, stage) in (machine(), stage()),
        connected in connected(),
        minutes in 0..60u64,
    ) {
        let hub = rollout.hub.clone();
        let at = Moment { hub: &hub, connected: &connected, now: rollout.started_at + Duration::from_secs(minutes * 60) };
        let target = rollout.target.clone();
        let first = reported(Some(&rollout), (&member, &target, stage.clone()), at);
        let after = applied(Some(&rollout), &first);

        let second = reported(after.as_ref(), (&member, &target, stage), at);

        prop_assert!(second.steps.is_empty(), "{second:?}");
    }
}
