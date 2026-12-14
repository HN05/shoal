use super::*;

fn pass(left: u64, updated: bool) -> EntryWaits {
    let id = QueueEntryId::from("restore".to_owned());
    let wait = EntryWait::Held {
        held_by: HeldBy::Memory {
            needed: 100,
            left,
            whole_machine: false,
        },
        machine: None,
    };
    let space = SpaceId::from("asleep".to_owned());
    EntryWaits {
        waits: HashMap::from([(id.clone(), wait)]),
        updated: updated.then_some((id, space)).into_iter().collect(),
    }
}

#[test]
fn a_new_memory_reading_updates_status_without_repeating_the_log() {
    let before = pass(1, true);
    let after = pass(2, true);
    assert_eq!(after.changes(&before), []);
    let hold = after.update_hold(&"restore".into());
    assert!(
        matches!(hold, Some(HeldBy::Memory { left: 2, .. })),
        "{hold:?}"
    );
}

#[test]
fn a_hold_is_reported_again_after_the_update_clears() {
    let held = pass(1, true);
    let cleared = pass(1, false);
    assert_eq!(cleared.changes(&held), []);
    assert_eq!(cleared.update_hold(&"restore".into()), None);
    assert_eq!(held.changes(&cleared).len(), 1);
}

#[test]
fn a_different_missing_reading_changes_the_reason() {
    use crate::model::MissingReading;

    let memory = HeldBy::Reading {
        reading: MissingReading::Memory,
    };
    let work = HeldBy::Reading {
        reading: MissingReading::WorkMemory,
    };
    assert!(!same_reason(&memory, &work));
    assert!(same_reason(&work, &work));
}
