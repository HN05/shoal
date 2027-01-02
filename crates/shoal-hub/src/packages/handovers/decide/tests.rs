use shoal_protocol::hub::packages::Departure;

use super::*;

fn current() -> OperationId {
    OperationId::from(7)
}

fn earlier() -> OperationId {
    OperationId::from(6)
}

fn recorded(standing: Option<&Standing>) -> Option<(OperationId, &Standing)> {
    standing.map(|standing| (current(), standing))
}

fn member(id: &str) -> MemberId {
    MemberId::from(id.to_owned())
}

fn plan() -> SpaceId {
    SpaceId::from("plan".to_owned())
}

fn standing(state: HandoverState, to: Option<&str>) -> Standing {
    Standing {
        state,
        handover: Handover {
            to: to.map(member),
            ..Handover::of(&plan())
        },
    }
}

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
    assert_eq!(
        ended(HandoverState::Importing, false),
        Some(HandoverState::Importing)
    );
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
    assert_eq!(
        claimed(claim(None, "desk", false)),
        (HandoverState::Claimed, Some(member("desk")))
    );
    assert_eq!(claim(None, "desk", true), Err(ClaimRefused::Connected));
    let continuing = Some(standing(HandoverState::Continuing, Some("desk")));
    assert_eq!(
        claimed(claim(continuing.clone(), "desk", true)),
        (HandoverState::Importing, Some(member("desk")))
    );
    assert_eq!(
        claim(continuing, "server", false),
        Err(ClaimRefused::HandedTo(member("desk")))
    );
    let unreleased = Some(standing(HandoverState::Placed, Some("desk")));
    assert_eq!(
        claimed(claim(unreleased.clone(), "server", false)),
        (HandoverState::Claimed, Some(member("server")))
    );
    assert_eq!(
        claim(unreleased, "server", true),
        Err(ClaimRefused::Connected)
    );
    let kept = Some(standing(HandoverState::Released, None));
    assert_eq!(
        claimed(claim(kept, "server", false)),
        (HandoverState::Claimed, Some(member("server")))
    );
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
    assert_eq!(elsewhere(Released, None, "laptop"), None);
    for state in [Placed, Kept, Claimed] {
        assert_eq!(elsewhere(state, Some("desk"), "laptop"), None);
    }
}

#[test]
fn a_hand_over_ends_once_the_machine_it_left_retired_its_copy_took_it_back_or_was_revoked() {
    let claimed = || Some(standing(HandoverState::Claimed, Some("desk")));
    assert_eq!(after(claimed(), Event::Retired), None);
    assert_eq!(after(claimed(), Event::Returned), None);
    assert_eq!(after(claimed(), Event::Revoked), None);
    for event in [Event::Retired, Event::Returned] {
        let continuing = Some(standing(HandoverState::Continuing, Some("desk")));
        assert_eq!(after(continuing, event), Some(HandoverState::Continuing));
    }
}

#[test]
fn a_machine_keeps_a_space_it_claims_back_or_that_is_listed_under_it_unclaimed() {
    let (laptop, desk) = (member("laptop"), member("desk"));
    assert_eq!(owed(&laptop, Some(&laptop), Some(&desk)), Owed::Report);
    assert_eq!(owed(&laptop, None, Some(&laptop)), Owed::Nothing);
    assert_eq!(owed(&laptop, None, Some(&desk)), Owed::Retirement);
    assert_eq!(owed(&laptop, None, None), Owed::Retirement);
}

#[test]
fn a_takeover_claim_retires_the_copy_still_listed_under_its_machine() {
    let (laptop, desk) = (member("laptop"), member("desk"));
    assert_eq!(owed(&laptop, Some(&desk), Some(&laptop)), Owed::Retirement);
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

#[test]
fn a_machine_gives_a_space_up_once_it_released_it() {
    let given_up = |state| given_up(&standing(state, None));
    use HandoverState::{Claimed, Continuing, Importing, Kept, Placed, Released};
    for state in [Released, Continuing, Importing, Claimed] {
        assert!(given_up(state), "{state:?}");
    }
    assert!(!given_up(Placed));
    assert!(!given_up(Kept));
}

mod properties;

/// A takeover through the pool waits released to no machine, in place of a
/// placement its dark machine never released, and never beside a hand-over
/// the hub carries on.
#[test]
fn a_takeover_through_the_pool_waits_released_to_no_machine() {
    use HandoverState::{Claimed, Continuing, Importing, Kept, Placed, Released};
    let taken = decide(&plan(), None, Event::TakenOver { connected: false }).unwrap();
    let Step::Record(taken) = taken else {
        panic!("a takeover through the pool starts a hand-over: {taken:?}");
    };
    assert_eq!(taken.state, Released);
    assert_eq!(taken.handover.to, None);
    assert_eq!(taken.handover.departure(), Departure::WentDark);
    for unreleased in [standing(Placed, Some("desk")), standing(Kept, None)] {
        let replaced = decide(
            &plan(),
            recorded(Some(&unreleased)),
            Event::TakenOver { connected: false },
        )
        .unwrap();
        assert!(matches!(replaced, Step::Replace(_)), "{replaced:?}");
    }
    for carried in [Released, Continuing, Importing, Claimed] {
        let carried = standing(carried, Some("desk"));
        assert!(
            decide(
                &plan(),
                recorded(Some(&carried)),
                Event::TakenOver { connected: false }
            )
            .is_err()
        );
    }
    // A machine that came back keeps its space.
    assert!(decide(&plan(), None, Event::TakenOver { connected: true }).is_err());
}

/// A grant of a space's task in the pool continues the hand-over the hub
/// keeps released to no machine on the winner.
#[test]
fn a_won_task_continues_its_space_on_the_winner() {
    let released = standing(HandoverState::Released, None);
    let to = member("desk");
    let continued = decide(
        &plan(),
        recorded(Some(&released)),
        Event::Continue { to: to.clone() },
    );
    let Ok(Step::Record(continuing)) = continued else {
        panic!("a released hand-over continues: {continued:?}");
    };
    assert!(continues_on(&continuing, &to));
    assert!(!continues_on(&continuing, &member("server")));
    assert!(pools(&Step::Record(continuing)));
}

/// The pool keeps a hand-over's task only while the hub carries it on.
#[test]
fn a_hand_over_keeps_its_task_in_the_pool_while_the_hub_carries_it_on() {
    use HandoverState::{Claimed, Continuing, Importing, Kept, Placed, Released};
    for state in [Released, Continuing, Importing] {
        assert!(
            pools(&Step::Record(standing(state, Some("desk")))),
            "{state:?}"
        );
    }
    for state in [Placed, Kept, Claimed] {
        assert!(
            !pools(&Step::Record(standing(state, Some("desk")))),
            "{state:?}"
        );
    }
    assert!(!pools(&Step::Finish));
    assert!(pools(&Step::Unchanged));
}

#[test]
fn a_space_its_winner_has_no_room_for_waits_for_another_machine() {
    let continuing = standing(HandoverState::Continuing, Some("desk"));
    let refused = decide(&plan(), recorded(Some(&continuing)), Event::Refused).unwrap();
    let Step::Record(released) = refused else {
        panic!("{refused:?}")
    };
    assert_eq!(released.state, HandoverState::Released);
    assert_eq!(released.handover.to, None);
    let claimed = Some(standing(HandoverState::Claimed, Some("desk")));
    let late = after(claimed, Event::Refused);
    assert_eq!(late, Some(HandoverState::Claimed));
}
