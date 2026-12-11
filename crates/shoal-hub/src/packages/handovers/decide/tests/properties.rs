//! Rules the decisions over a space's hand-over hold for every input.
use proptest::{option, prelude::*};
use shoal_core::test_support::properties::config;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_store::operations::OperationId;

use super::super::{ClaimRefused, Event, Standing, Step, decide, decide_claim};
use crate::packages::handovers::records::{Handover, HandoverState};

fn plan() -> SpaceId {
    SpaceId::from("plan".to_owned())
}

/// The ID the store records the hand-over under.
const CURRENT: i64 = 2;

/// The hand-over a release names: the one recorded, or an earlier one.
fn handover() -> impl Strategy<Value = OperationId> {
    prop_oneof![Just(CURRENT), Just(CURRENT - 1)].prop_map(OperationId::from)
}

/// `standing`, as the store records it under [`CURRENT`].
fn recorded(standing: Option<&Standing>) -> Option<(OperationId, &Standing)> {
    standing.map(|standing| (OperationId::from(CURRENT), standing))
}

fn machine() -> impl Strategy<Value = MemberId> {
    prop_oneof![Just("desk"), Just("server")].prop_map(|id| MemberId::from(id.to_owned()))
}

fn state() -> impl Strategy<Value = HandoverState> {
    prop_oneof![
        Just(HandoverState::Placed),
        Just(HandoverState::Kept),
        Just(HandoverState::Released),
        Just(HandoverState::Continuing),
        Just(HandoverState::Importing),
        Just(HandoverState::Claimed),
    ]
}

fn standing() -> impl Strategy<Value = Standing> {
    (state(), option::of(machine())).prop_map(|(state, to)| Standing {
        state,
        handover: Handover {
            to,
            ..Handover::of(&plan())
        },
    })
}

/// The events that carry nothing a test must build with care.
fn event() -> impl Strategy<Value = Event> {
    prop_oneof![
        Just(Event::Unanswered),
        handover().prop_map(|handover| Event::Released { handover }),
        Just(Event::Back),
        machine().prop_map(|to| Event::Continue { to }),
        any::<bool>().prop_map(|answered| Event::Continued { answered }),
        machine().prop_map(|on| Event::Arrived { on }),
        Just(Event::Retired),
        Just(Event::Revoked),
    ]
}

/// The hand-over `before` once `step` was recorded.
fn applied(before: Option<Standing>, step: Step) -> Option<Standing> {
    match step {
        Step::Unchanged => before,
        Step::Record(after) | Step::Replace(after) => Some(after),
        Step::Finish => None,
    }
}

proptest! {
    #![proptest_config(config())]

    /// An event that arrives again, as after a crash or a retry, changes
    /// nothing more than it did the first time, or is refused as a second
    /// release is.
    #[test]
    fn a_repeated_event_changes_nothing_more(
        before in option::of(standing()),
        event in event(),
    ) {
        if let Ok(step) = decide(&plan(), recorded(before.as_ref()), event.clone()) {
            let once = applied(before, step);
            match decide(&plan(), recorded(once.as_ref()), event) {
                Ok(again) => prop_assert_eq!(applied(once.clone(), again), once),
                Err(error) => prop_assert!(
                    format!("{error:#}").contains("waits for its machine's word"),
                    "{error:#}"
                ),
            }
        }
    }

    /// The hub takes a release only for the hand-over it records, and
    /// changes nothing on one that names another.
    #[test]
    fn a_release_names_the_hand_over_it_takes(
        before in option::of(standing()),
        handover in handover(),
    ) {
        let decided = decide(&plan(), recorded(before.as_ref()), Event::Released { handover });
        if handover != OperationId::from(CURRENT) {
            prop_assert!(decided.is_err());
        }
    }

    /// A repeated claim, as when the claimer asks again after a lost
    /// answer, changes nothing more, whether its machine came back since.
    #[test]
    fn a_repeated_claim_changes_nothing_more(
        before in option::of(standing()),
        claimer in machine(),
        connected in any::<bool>(),
        connected_again in any::<bool>(),
    ) {
        if let Ok(step) = decide_claim(&plan(), before.as_ref(), &claimer, connected) {
            let once = applied(before, step);
            let again = decide_claim(&plan(), once.as_ref(), &claimer, connected_again);
            prop_assert_eq!(again, Ok(Step::Unchanged));
        }
    }

    /// No claim goes through while the hub hands the space to another
    /// machine, and none while the machine it leaves is connected, unless
    /// that machine handed it to the claimer, whose claim then imports it.
    #[test]
    fn a_claim_never_takes_a_space_handed_elsewhere_or_from_a_connected_machine(
        before in option::of(standing()),
        claimer in machine(),
        connected in any::<bool>(),
    ) {
        let decided = decide_claim(&plan(), before.as_ref(), &claimer, connected);
        let to = before.as_ref().and_then(|before| before.handover.to.clone());
        let state = before.as_ref().map(|before| before.state);
        let ours = to.as_ref() == Some(&claimer);
        let handed = state == Some(HandoverState::Continuing) && ours;
        let elsewhere = matches!(
            state,
            Some(HandoverState::Released | HandoverState::Continuing | HandoverState::Importing)
        ) && to.is_some() && !ours;
        let repeated =
            matches!(state, Some(HandoverState::Importing | HandoverState::Claimed)) && ours;
        match decided {
            Ok(Step::Record(after)) if handed => {
                prop_assert_eq!(after.state, HandoverState::Importing);
                prop_assert_eq!(after.handover.to, Some(claimer));
            }
            Ok(Step::Record(after)) => {
                prop_assert!(!elsewhere && !repeated && !connected);
                prop_assert_eq!(after.state, HandoverState::Claimed);
                prop_assert_eq!(after.handover.to, Some(claimer));
            }
            Ok(step) => {
                prop_assert!(repeated);
                prop_assert_eq!(step, Step::Unchanged);
            }
            Err(ClaimRefused::HandedTo(other)) => prop_assert!(elsewhere && to == Some(other)),
            Err(ClaimRefused::Connected) => prop_assert!(connected && !handed && !elsewhere),
        }
    }
}
