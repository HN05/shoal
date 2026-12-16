use super::*;

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

fn id(name: &str) -> QueueEntryId {
    QueueEntryId::from(name)
}

fn hold(reason: WaitReason, seconds: u64) -> Hold {
    Hold { reason, seconds }
}

/// The tallies after passes at each time of `passes`, each seeing the
/// entry `entry` held by its reason.
fn after(passes: &[(i64, WaitReason)]) -> HashMap<QueueEntryId, Tally> {
    (passes.iter()).fold(HashMap::new(), |tallies, (seconds, reason)| {
        let reasons = HashMap::from([(id("entry"), *reason)]);
        observed(tallies, at(*seconds), reasons, &[])
    })
}

#[test]
fn each_reason_counts_from_the_pass_that_saw_it_to_the_next_that_saw_another() {
    let mut tallies = after(&[
        (100, WaitReason::Memory),
        (130, WaitReason::Memory),
        (160, WaitReason::Blocked),
        (200, WaitReason::Memory),
    ]);
    let tally = tallies.remove(&id("entry")).unwrap();

    assert_eq!(
        tally.holds(at(260)),
        [hold(WaitReason::Memory, 120), hold(WaitReason::Blocked, 40)]
    );
}

#[test]
fn an_admitted_entry_keeps_its_tally_and_one_no_pass_saw_loses_it() {
    let reasons = HashMap::from([
        (id("admitted"), WaitReason::Disk),
        (id("cancelled"), WaitReason::Disk),
    ]);
    let tallies = observed(HashMap::new(), at(100), reasons, &[]);

    let next = observed(tallies, at(150), HashMap::new(), &[id("admitted")]);

    let mut kept: Vec<_> = next.into_iter().collect();
    assert_eq!(kept.len(), 1);
    let (entry, tally) = kept.remove(0);
    assert_eq!(entry, id("admitted"));
    assert_eq!(tally.holds(at(150)), [hold(WaitReason::Disk, 50)]);
}

#[test]
fn a_light_agent_records_no_memory() {
    let waiter = Waiter {
        kind: WaitKind::Launch,
        repository: None,
        space: None,
        run: None,
        queued_at: at(1),
        light: true,
        pooled: false,
    };

    let wait = QueueWait::new(id("chat"), waiter, None, Some(1 << 30), Vec::new());

    assert_eq!(wait.memory, None);
}
