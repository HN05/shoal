use super::*;
use shoal_protocol::sessions::HostName;

fn block(id: &str) -> Origin {
    Origin::created(HostName::Rex, id.to_owned())
}

fn space() -> SpaceId {
    SpaceId::from("space".to_owned())
}

fn saved(origin: &str) -> Option<Saved> {
    Some(Saved {
        space: space(),
        origin: Some(block(origin)),
        claimed: false,
    })
}

fn restore(queued: bool, started_here: bool) -> Option<Restore> {
    Some(Restore {
        entry: QueueEntryId::from("entry".to_owned()),
        queued,
        started_here,
    })
}

fn declined(reason: Declined) -> Decision {
    Decision::Answer(RestoreHere::Declined {
        reason,
        space: Some(space()),
    })
}

#[test]
fn the_agents_own_place_carries_its_queued_restore() {
    let recorded = Recorded {
        saved: saved("block:1"),
        restore: restore(true, true),
        ..Recorded::default()
    };
    assert_eq!(
        restore_here(&recorded, &block("block:1")),
        Decision::Carry {
            space: space(),
            entry: QueueEntryId::from("entry".to_owned()),
        }
    );
}

#[test]
fn another_place_waiting_wrapper_or_claim_is_declined() {
    let elsewhere = Recorded {
        saved: saved("block:2"),
        restore: restore(true, true),
        ..Recorded::default()
    };
    let waiting_wrapper = Recorded {
        saved: saved("block:1"),
        restore: restore(true, false),
        ..Recorded::default()
    };
    let claimed = Recorded {
        saved: saved("block:1").map(|saved| Saved {
            claimed: true,
            ..saved
        }),
        restore: restore(true, true),
        ..Recorded::default()
    };
    for recorded in [elsewhere, waiting_wrapper, claimed] {
        let decision = restore_here(&recorded, &block("block:1"));
        assert_eq!(decision, declined(Declined::Elsewhere), "{recorded:?}");
    }
}

#[test]
fn an_agent_left_for_shoal_resume_stays_stopped() {
    let recorded = Recorded {
        saved: saved("block:1"),
        ..Recorded::default()
    };
    assert_eq!(
        restore_here(&recorded, &block("block:1")),
        declined(Declined::Stopped)
    );
}

#[test]
fn a_run_or_restore_on_its_way_asks_again() {
    let unsaved = Recorded {
        running: true,
        ..Recorded::default()
    };
    let unqueued = Recorded {
        running: true,
        saved: saved("block:1"),
        restore: None,
    };
    // The worker that restarted the server has yet to return the restore.
    let returning = Recorded {
        saved: saved("block:1"),
        restore: restore(false, true),
        ..Recorded::default()
    };
    for recorded in [unsaved, unqueued, returning] {
        let decision = restore_here(&recorded, &block("block:1"));
        assert_eq!(
            decision,
            Decision::Answer(RestoreHere::Pending),
            "{recorded:?}"
        );
    }
}

#[test]
fn a_forgotten_run_leaves_nothing_to_restore() {
    assert_eq!(
        restore_here(&Recorded::default(), &block("block:1")),
        Decision::Answer(RestoreHere::Declined {
            reason: Declined::Gone,
            space: None,
        })
    );
}
