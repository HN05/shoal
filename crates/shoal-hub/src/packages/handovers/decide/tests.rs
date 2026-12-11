use super::*;

/// The ID the store records the hand-over of `plan` under.
fn current() -> OperationId {
    OperationId::from(7)
}

/// The ID of an earlier hand-over of `plan`, which ended.
fn earlier() -> OperationId {
    OperationId::from(6)
}

/// `standing`, as the store records it under [`current`].
fn recorded(standing: Option<&Standing>) -> Option<(OperationId, &Standing)> {
    standing.map(|standing| (current(), standing))
}

fn member(id: &str) -> MemberId {
    MemberId::from(id.to_owned())
}

fn plan() -> SpaceId {
    SpaceId::from("plan".to_owned())
}

/// The hand-over of `plan` in `state`, towards `to`.
fn standing(state: HandoverState, to: Option<&str>) -> Standing {
    Standing {
        state,
        handover: Handover {
            to: to.map(member),
            ..Handover::of(&plan())
        },
    }
}

/// The state `event` moves `before` to, none once the hand-over ends.
fn after(before: Option<Standing>, event: Event) -> Option<HandoverState> {
    match decide(&plan(), recorded(before.as_ref()), event).unwrap() {
        Step::Unchanged => before.map(|before| before.state),
        Step::Record(after) | Step::Replace(after) => Some(after.state),
        Step::Finish => None,
    }
}

#[test]
fn a_placement_waits_for_the_release_on_a_machine_or_on_the_hub() {
    let placed = |to: Option<&str>| {
        let handover = Handover {
            to: to.map(member),
            ..Handover::of(&plan())
        };
        after(None, Event::Placed { handover })
    };
    assert_eq!(placed(Some("desk")), Some(HandoverState::Placed));
    assert_eq!(placed(None), Some(HandoverState::Kept));
}

#[test]
fn a_release_comes_once() {
    let placed = Some(standing(HandoverState::Placed, Some("desk")));
    assert_eq!(
        after(
            placed,
            Event::Released {
                handover: current()
            }
        ),
        Some(HandoverState::Released)
    );
    let again = Some(standing(HandoverState::Released, Some("desk")));
    let released = Event::Released {
        handover: current(),
    };
    assert!(decide(&plan(), recorded(again.as_ref()), released).is_err());
}

#[test]
fn a_release_of_an_earlier_placement_leaves_the_later_one() {
    for state in [HandoverState::Placed, HandoverState::Kept] {
        let placed = standing(state, Some("desk"));
        let late = Event::Released {
            handover: earlier(),
        };
        assert!(decide(&plan(), recorded(Some(&placed)), late).is_err());
    }
}

#[test]
fn a_machine_that_is_back_keeps_each_space_no_machine_was_chosen_for() {
    let back = |state, to| after(Some(standing(state, to)), Event::Back);
    assert_eq!(back(HandoverState::Placed, Some("desk")), None);
    assert_eq!(back(HandoverState::Kept, None), None);
    assert_eq!(back(HandoverState::Released, None), None);
    // A choice made first goes ahead.
    let chosen = [
        (HandoverState::Released, Some("desk")),
        (HandoverState::Continuing, Some("desk")),
        (HandoverState::Importing, Some("desk")),
        (HandoverState::Claimed, Some("desk")),
    ];
    for (state, to) in chosen {
        assert_eq!(back(state, to), Some(state));
    }
}

#[test]
fn a_space_kept_on_the_hub_continues_on_the_machine_chosen_later_unless_it_stayed() {
    let kept = Some(standing(HandoverState::Released, None));
    let continued = decide(
        &plan(),
        recorded(kept.as_ref()),
        Event::Continue { to: member("desk") },
    );
    let Step::Record(continuing) = continued.unwrap() else {
        panic!("the kept space does not continue");
    };
    assert_eq!(continuing.state, HandoverState::Continuing);
    assert_eq!(continuing.handover.to, Some(member("desk")));
    // Once its machine was back, the hand-over ended and nothing records it.
    assert_eq!(after(None, Event::Continue { to: member("desk") }), None);
}

#[test]
fn a_continue_call_ends_by_its_answer_and_by_whether_the_machine_claimed_the_space() {
    let ended = |state, answered| {
        after(
            Some(standing(state, Some("desk"))),
            Event::Continued { answered },
        )
    };
    assert_eq!(
        ended(HandoverState::Importing, true),
        Some(HandoverState::Claimed)
    );
    // An import the claim began may still run, so the hub asks again.
    assert_eq!(
        ended(HandoverState::Importing, false),
        Some(HandoverState::Importing)
    );
    // Without a claim, the space stays where it is.
    assert_eq!(ended(HandoverState::Continuing, false), None);
}

#[test]
fn the_chosen_machine_s_report_of_the_space_ends_its_import_as_its_answer_would() {
    let arrived = |state, on: &str| {
        after(
            Some(standing(state, Some("desk"))),
            Event::Arrived { on: member(on) },
        )
    };
    assert_eq!(
        arrived(HandoverState::Importing, "desk"),
        Some(HandoverState::Claimed)
    );
    assert_eq!(
        arrived(HandoverState::Importing, "server"),
        Some(HandoverState::Importing)
    );
    // Without its claim, the space is not that machine's to report.
    assert_eq!(
        arrived(HandoverState::Continuing, "desk"),
        Some(HandoverState::Continuing)
    );
}

#[test]
fn a_claim_takes_a_space_over_only_while_its_machine_is_away_or_handed_it_to_the_claimer() {
    let claim = |before: Option<Standing>, claimer: &str, connected| {
        decide_claim(&plan(), before.as_ref(), &member(claimer), connected)
    };
    let claimed = |step: Result<Step, ClaimRefused>| match step.unwrap() {
        Step::Record(after) => (after.state, after.handover.to),
        step => panic!("{step:?}"),
    };
    // A restore of an offline machine's space.
    assert_eq!(
        claimed(claim(None, "desk", false)),
        (HandoverState::Claimed, Some(member("desk")))
    );
    assert_eq!(claim(None, "desk", true), Err(ClaimRefused::Connected));
    // The machine the hub asked to continue it, while the one it left is
    // still connected, which then imports it.
    let continuing = Some(standing(HandoverState::Continuing, Some("desk")));
    assert_eq!(
        claimed(claim(continuing.clone(), "desk", true)),
        (HandoverState::Importing, Some(member("desk")))
    );
    assert_eq!(
        claim(continuing, "server", false),
        Err(ClaimRefused::HandedTo(member("desk")))
    );
    // A restore once the machine that died before releasing it is away.
    let unreleased = Some(standing(HandoverState::Placed, Some("desk")));
    assert_eq!(
        claimed(claim(unreleased.clone(), "server", false)),
        (HandoverState::Claimed, Some(member("server")))
    );
    assert_eq!(
        claim(unreleased, "server", true),
        Err(ClaimRefused::Connected)
    );
    // A restore while the hub keeps the space for want of a machine.
    let kept = Some(standing(HandoverState::Released, None));
    assert_eq!(
        claimed(claim(kept, "server", false)),
        (HandoverState::Claimed, Some(member("server")))
    );
    // A repeated claim changes nothing.
    for state in [HandoverState::Importing, HandoverState::Claimed] {
        let taken = Some(standing(state, Some("desk")));
        assert_eq!(claim(taken, "desk", true), Ok(Step::Unchanged));
    }
}

#[test]
fn a_hand_over_hands_its_space_elsewhere_from_its_release_until_the_chosen_machine_has_it() {
    use HandoverState::{Claimed, Continuing, Importing, Kept, Placed, Released};
    let elsewhere = |state, to: Option<&str>, claimer: &str| {
        handed_elsewhere(&standing(state, to), &member(claimer)).cloned()
    };
    for state in [Released, Continuing, Importing] {
        assert_eq!(
            elsewhere(state, Some("desk"), "laptop"),
            Some(member("desk"))
        );
        assert_eq!(elsewhere(state, Some("desk"), "desk"), None);
    }
    // The hub keeps a released space it chose no machine for.
    assert_eq!(elsewhere(Released, None, "laptop"), None);
    for state in [Placed, Kept, Claimed] {
        assert_eq!(elsewhere(state, Some("desk"), "laptop"), None);
    }
}

#[test]
fn a_hand_over_ends_once_the_machine_it_left_retired_its_copy_or_was_revoked() {
    let claimed = || Some(standing(HandoverState::Claimed, Some("desk")));
    assert_eq!(after(claimed(), Event::Retired), None);
    assert_eq!(after(claimed(), Event::Revoked), None);
    let continuing = Some(standing(HandoverState::Continuing, Some("desk")));
    assert_eq!(
        after(continuing, Event::Retired),
        Some(HandoverState::Continuing)
    );
}

#[test]
fn a_release_never_confirmed_stays_its_machine_s_own_only_while_no_other_machine_was_chosen() {
    let unchosen = |state, to| unchosen(Some(&standing(state, to)), false);
    assert!(unchosen(HandoverState::Placed, Some("desk")));
    assert!(unchosen(HandoverState::Kept, None));
    assert!(unchosen(HandoverState::Released, None));
    assert!(!unchosen(HandoverState::Released, Some("desk")));
    assert!(!unchosen(HandoverState::Continuing, Some("desk")));
    assert!(!unchosen(HandoverState::Importing, Some("desk")));
    assert!(!unchosen(HandoverState::Claimed, Some("desk")));
    // Once the hand-over ended, the directory tells: it stayed, or it
    // continued elsewhere and the other machine's claim moved it.
    assert!(super::unchosen(None, true));
    assert!(!super::unchosen(None, false));
}

#[test]
fn a_task_carries_a_released_or_continuing_space_on() {
    let carried = |state| carried_on(&standing(state, Some("desk")));
    for state in [
        HandoverState::Released,
        HandoverState::Continuing,
        HandoverState::Importing,
    ] {
        assert!(carried(state), "{state:?}");
    }
    assert!(!carried(HandoverState::Placed));
    assert!(!carried(HandoverState::Claimed));
}

mod properties;
