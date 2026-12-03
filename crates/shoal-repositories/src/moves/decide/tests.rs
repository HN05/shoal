use std::collections::BTreeMap;

use super::*;

fn record() -> MoveRecord {
    MoveRecord {
        source: "/old/repo".into(),
        destination: "/new/repo".into(),
        source_id: "1:2".to_owned(),
        destination_id: "1:3".to_owned(),
        states: BTreeMap::new(),
    }
}

/// Every event, with each combination of what the directories hold.
fn events() -> Vec<Event> {
    let mut events = vec![Event::Moved, Event::StepEnded];
    for bits in 0..8 {
        events.push(Event::Found(Found {
            source: bits & 1 != 0,
            renamed: bits & 2 != 0,
            reserved: bits & 4 != 0,
        }));
    }
    events
}

fn found(source: bool, renamed: bool, reserved: bool) -> Event {
    Event::Found(Found {
        source,
        renamed,
        reserved,
    })
}

fn decided(state: MoveState, event: Event) -> Decision {
    decide(state, &record(), &event).expect("a decision")
}

#[test]
fn a_finished_copy_or_rename_switches_the_records() {
    assert_eq!(
        decided(MoveState::Moving, Event::Moved),
        Decision {
            next: Next::Move(MoveState::Switched),
            change: Some(Change::PointAtDestination),
            effect: None,
        }
    );
}

#[test]
fn a_source_still_in_place_rolls_an_unswitched_move_back() {
    // A copy keeps the source until the move settles, so one that stopped
    // partway, or before its switch, finds both.
    for event in [found(true, false, false), found(true, false, true)] {
        assert_eq!(
            decided(MoveState::Moving, event),
            Decision {
                next: Next::Move(MoveState::RollingBack),
                change: None,
                effect: Some(Effect::RemoveDestination),
            }
        );
    }
}

#[test]
fn a_rename_found_after_a_restart_switches_and_settles() {
    assert_eq!(
        decided(MoveState::Moving, found(false, true, false)),
        Decision {
            next: Next::Move(MoveState::Switched),
            change: Some(Change::PointAtDestination),
            effect: Some(Effect::Settle),
        }
    );
}

#[test]
fn a_directory_in_neither_place_is_refused_before_the_switch() {
    for event in [found(false, false, false), found(false, false, true)] {
        let refused = decide(MoveState::Moving, &record(), &event).unwrap_err();
        assert!(
            refused.to_string().contains("neither in place"),
            "{refused:#}"
        );
    }
}

#[test]
fn a_switched_move_settles_once_its_destination_holds_the_directory() {
    for event in [found(true, true, false), found(true, false, true)] {
        assert_eq!(
            decided(MoveState::Switched, event),
            Decision {
                next: Next::Stay,
                change: None,
                effect: Some(Effect::Settle),
            }
        );
    }
    let refused = decide(MoveState::Switched, &record(), &found(true, false, false)).unwrap_err();
    assert!(refused.to_string().contains("unavailable"), "{refused:#}");
}

#[test]
fn a_rollback_goes_on_while_the_source_is_in_place() {
    for event in [found(true, false, false), found(true, false, true)] {
        assert_eq!(
            decided(MoveState::RollingBack, event),
            Decision {
                next: Next::Stay,
                change: None,
                effect: Some(Effect::RemoveDestination),
            }
        );
    }
}

#[test]
fn a_rollback_whose_source_went_missing_keeps_the_destination() {
    for event in [found(false, false, true), found(false, false, false)] {
        let refused = decide(MoveState::RollingBack, &record(), &event).unwrap_err();
        assert!(refused.to_string().contains("went missing"), "{refused:#}");
    }
}

#[test]
fn an_ended_step_finishes_the_move_and_returns_the_workspaces() {
    for state in [MoveState::RollingBack, MoveState::Switched] {
        assert_eq!(
            decided(state, Event::StepEnded),
            Decision {
                next: Next::Finish,
                change: Some(Change::RestoreStates),
                effect: None,
            }
        );
    }
}

#[test]
fn no_decision_loses_the_only_copy_or_finishes_without_returning_the_workspaces() {
    for state in [
        MoveState::Moving,
        MoveState::RollingBack,
        MoveState::Switched,
    ] {
        for event in events() {
            let Ok(decision) = decide(state, &record(), &event) else {
                continue;
            };
            if state == MoveState::Switched {
                assert_ne!(decision.effect, Some(Effect::RemoveDestination));
                assert!(matches!(decision.next, Next::Stay | Next::Finish));
            }
            if decision.effect == Some(Effect::RemoveDestination) {
                assert!(
                    matches!(event, Event::Found(Found { source: true, .. })),
                    "{state} on {event:?} deletes the destination without the source"
                );
            }
            assert_eq!(
                decision.next == Next::Finish,
                decision.change == Some(Change::RestoreStates),
                "{state} on {event:?}"
            );
            assert_eq!(
                decision.next == Next::Move(MoveState::Switched),
                decision.change == Some(Change::PointAtDestination),
                "{state} on {event:?}"
            );
        }
    }
}
