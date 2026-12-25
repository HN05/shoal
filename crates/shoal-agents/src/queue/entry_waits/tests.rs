use super::*;
use crate::model::MissingReading;

fn held(held_by: HeldBy) -> EntryWait {
    EntryWait::Held {
        held_by,
        machine: None,
    }
}

fn id(name: &str) -> QueueEntryId {
    QueueEntryId::from(name.to_owned())
}

#[test]
fn a_pass_gives_each_waiting_entry_one_state() {
    let reasons = HashMap::from([
        (id("held"), WaitReason::MaxHeavyAgents),
        (id("blocked"), WaitReason::Blocked),
        (id("asleep"), WaitReason::Update),
        (id("stopped"), WaitReason::Recovery),
        (id("staggered"), WaitReason::Other),
        (id("unnamed"), WaitReason::Memory),
    ]);
    let named = HashMap::from([
        (id("held"), HeldBy::MaxHeavyAgents),
        (id("blocked"), HeldBy::Disk),
    ]);
    let waits = seen_waits(&reasons, &named, None);
    let expected = HashMap::from([
        (id("held"), held(HeldBy::MaxHeavyAgents)),
        (id("blocked"), EntryWait::Blocked),
        (id("asleep"), EntryWait::WaitsForUpdate),
        (id("stopped"), held(HeldBy::Recovery)),
        (id("staggered"), EntryWait::Next),
        // A reason the pass names without a hold, such as an entry that
        // arrived after it held the others, leaves nothing to show.
        (id("unnamed"), EntryWait::Next),
    ]);
    assert_eq!(waits, expected);
}

#[test]
fn an_entrys_own_blockers_decide_the_listed_state_whatever_the_pass_saw() {
    let seen = Some(held(HeldBy::Disk));
    assert_eq!(
        listed_wait(Blockers::OfEntry, seen, true),
        EntryWait::Blocked
    );
}

#[test]
fn a_named_hold_outranks_an_update_wait() {
    let backoff = HeldBy::OomBackoff {
        kills: 2,
        until: crate::time::UnixTime::from_seconds(60),
    };
    let reasons = HashMap::from([(id("restore"), WaitReason::Update)]);
    let named = HashMap::from([(id("restore"), backoff.clone())]);
    let waits = seen_waits(&reasons, &named, None);
    assert_eq!(waits[&id("restore")], held(backoff));
}

#[test]
fn a_hold_the_pass_named_stands_while_the_space_stays_blocked() {
    let seen = held(HeldBy::MaxHeavyAgents);
    let listed = listed_wait(Blockers::OfSpace, Some(seen.clone()), false);
    assert_eq!(listed, seen);
    let waiting = Some(EntryWait::WaitsForUpdate);
    assert_eq!(
        listed_wait(Blockers::OfSpace, waiting, false),
        EntryWait::Blocked
    );
    assert_eq!(
        listed_wait(Blockers::OfEntry, Some(seen), false),
        EntryWait::Blocked
    );
}

#[test]
fn only_remaining_blockers_block_an_entry() {
    let blocker = ["fix-login".to_owned()];
    assert_eq!(Blockers::of(&blocker, None), Blockers::OfEntry);
    assert_eq!(Blockers::of(&[], Some(&blocker)), Blockers::OfSpace);
    let cleared = Blockers::of(&[], Some(&[]));
    assert_eq!(cleared, Blockers::None);
    assert_eq!(
        listed_wait(cleared, Some(EntryWait::Next), false),
        EntryWait::Next
    );
}

#[test]
fn an_entry_whose_blockers_cleared_since_the_pass_is_next() {
    let seen = Some(EntryWait::Blocked);
    assert_eq!(listed_wait(Blockers::None, seen, false), EntryWait::Next);
}

#[test]
fn the_listing_keeps_what_the_pass_saw_over_the_stopped_agent() {
    let seen = held(HeldBy::MaxHeavyAgents);
    assert_eq!(listed_wait(Blockers::None, Some(seen.clone()), true), seen);
    assert_eq!(
        listed_wait(Blockers::None, Some(EntryWait::Next), true),
        EntryWait::Next
    );
}

#[test]
fn a_resumed_agent_waits_for_no_update_the_pass_saw_it_wait_for() {
    let seen = Some(EntryWait::WaitsForUpdate);
    assert_eq!(
        listed_wait(Blockers::None, seen.clone(), false),
        EntryWait::Next
    );
    assert_eq!(
        listed_wait(Blockers::None, seen, true),
        EntryWait::WaitsForUpdate
    );
}

#[test]
fn an_entry_no_pass_saw_is_next_unless_it_waits_for_an_update() {
    assert_eq!(listed_wait(Blockers::None, None, false), EntryWait::Next);
    assert_eq!(
        listed_wait(Blockers::None, None, true),
        EntryWait::WaitsForUpdate
    );
}

fn memory_hold(used_percent: u8) -> HoldCause {
    HoldCause::Memory {
        used_percent,
        stall_percent: None,
        full_stall_percent: None,
        opens: crate::model::OpenLevels {
            used_percent: 80,
            stall_percent: 1,
            full_stall_percent: 3,
        },
        stop: crate::model::MemoryLevel {
            used_percent: 98,
            stall_percent: 7,
        },
    }
}

#[test]
fn a_machine_hold_marks_the_entries_it_explains() {
    let memory = memory_hold(95);
    let reasons = HashMap::from([
        (id("build"), WaitReason::Memory),
        (id("restore"), WaitReason::Recovery),
        (id("job"), WaitReason::MaxJobs),
        (id("asleep"), WaitReason::Update),
    ]);
    let named = HashMap::from([
        (id("build"), HeldBy::BehindUnestimated),
        (id("job"), HeldBy::MaxJobs),
    ]);
    let waits = seen_waits(&reasons, &named, Some(&memory));
    let machine = |held_by| EntryWait::Held {
        held_by,
        machine: Some(memory.clone()),
    };
    assert_eq!(waits[&id("build")], machine(HeldBy::BehindUnestimated));
    assert_eq!(waits[&id("restore")], machine(HeldBy::Recovery));
    assert_eq!(waits[&id("job")], held(HeldBy::MaxJobs));
    assert_eq!(waits[&id("asleep")], EntryWait::WaitsForUpdate);
    assert_eq!(held_for_memory(waits.values()), 2);
}

fn disk_hold() -> HoldCause {
    let path = std::path::PathBuf::from("/workspaces");
    HoldCause::Disk {
        path,
        free: 1,
        opens: 2,
    }
}

#[test]
fn a_disk_hold_explains_no_wait_for_memory() {
    let disk = disk_hold();
    assert!(explains(&disk, &HeldBy::Disk));
    assert!(!explains(&disk, &HeldBy::BehindUnestimated));
    assert!(!explains(&disk, &HeldBy::Pressure));
}

#[test]
fn a_missing_reading_explains_the_hold_that_names_it() {
    let reading = MissingReading::WorkMemory;
    let missing = HoldCause::Reading { reading };
    assert!(explains(&missing, &HeldBy::BehindUnestimated));
    assert!(explains(&missing, &HeldBy::Reading { reading }));
    let cpu = MissingReading::Cpu;
    assert!(!explains(&missing, &HeldBy::Reading { reading: cpu }));
    assert!(!explains(&missing, &HeldBy::Disk));
    assert!(!explains(&missing, &HeldBy::MaxHeavyAgents));
}

#[test]
fn memory_pressure_is_explained_by_its_machine_hold() {
    let memory = memory_hold(99);
    let reasons = HashMap::from([(id("agent"), WaitReason::Pressure)]);
    let named = HashMap::from([(id("agent"), HeldBy::Pressure)]);
    let waits = seen_waits(&reasons, &named, Some(&memory));
    let wait = EntryWait::Held {
        held_by: HeldBy::Pressure,
        machine: Some(memory),
    };
    assert_eq!(waits[&id("agent")], wait);
}
