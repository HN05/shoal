use super::*;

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
    match decide(&plan(), before.as_ref(), event).unwrap() {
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
fn a_release_comes_once_and_only_after_the_workspace_a_chat_follows() {
    let placed = || Some(standing(HandoverState::Placed, Some("desk")));
    let released = |workspace| Event::Released { workspace };
    assert_eq!(
        after(placed(), released(None)),
        Some(HandoverState::Released)
    );
    let workspace = Some(HandoverState::Placed);
    assert!(decide(&plan(), placed().as_ref(), released(workspace)).is_err());
    let workspace = Some(HandoverState::Continuing);
    assert_eq!(
        after(placed(), released(workspace)),
        Some(HandoverState::Released)
    );
    let again = Some(standing(HandoverState::Released, Some("desk")));
    assert!(decide(&plan(), again.as_ref(), released(None)).is_err());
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
        kept.as_ref(),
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
fn a_chat_goes_where_its_workspace_went_and_stays_where_it_stayed() {
    let chat = || {
        let mut chat = standing(HandoverState::Released, None);
        chat.handover.within = Some(SpaceId::from("fix".to_owned()));
        Some(chat)
    };
    let workspace = |state| Some(standing(state, Some("desk")));
    let claimed = workspace(HandoverState::Claimed);
    let event = follow(claimed.as_ref()).unwrap();
    let Step::Record(followed) = decide(&plan(), chat().as_ref(), event).unwrap() else {
        panic!("the chat does not follow its workspace");
    };
    assert_eq!(followed.state, HandoverState::Continuing);
    assert_eq!(followed.handover.to, Some(member("desk")));
    // A workspace whose continuation goes on keeps its chat waiting.
    let importing = workspace(HandoverState::Importing);
    assert!(follow(importing.as_ref()).is_none());
    // A workspace that stayed keeps its chat with it.
    assert_eq!(after(chat(), follow(None).unwrap()), None);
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
fn a_task_carries_a_released_space_on_but_a_chat_which_its_workspace_moves() {
    let carried = |state, within: Option<&str>| {
        let mut standing = standing(state, Some("desk"));
        standing.handover.within = within.map(|id| SpaceId::from(id.to_owned()));
        carried_on(&standing)
    };
    assert!(carried(HandoverState::Released, None));
    assert!(!carried(HandoverState::Released, Some("fix")));
    assert!(carried(HandoverState::Continuing, Some("fix")));
    assert!(carried(HandoverState::Importing, None));
    assert!(!carried(HandoverState::Placed, None));
    assert!(!carried(HandoverState::Claimed, None));
}

mod properties;
