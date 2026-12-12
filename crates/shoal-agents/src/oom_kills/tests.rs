use super::*;

/// The restore after the first kill waits for nothing more, and each
/// further kill before a finished turn doubles the wait, up to two hours.
#[test]
fn restores_back_off_as_kills_repeat() {
    let killed_at = UnixTime::from_seconds(1_000_000);
    let waits: Vec<u64> = (1..=7)
        .map(|kills| OomKills { kills, killed_at })
        .map(|kills| kills.restores_after().duration_since(killed_at).as_secs() / 60)
        .collect();
    assert_eq!(waits, [0, 5, 10, 20, 40, 80, 120]);
}

#[test]
fn a_finished_turn_forgets_the_kills() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let id = SpaceId::from("space");
    let at = UnixTime::from_seconds(1_000_000);
    assert!(record(db, &id, &"first".into(), at));
    // A kill counts once, whether reported or named by its record.
    assert!(!record(db, &id, &"first".into(), at));
    assert!(record(db, &id, &"second".into(), at));
    let counted = Some(OomKills {
        kills: 2,
        killed_at: at,
    });
    assert_eq!(get(&db.state(), &id), counted);
    // A failed turn and a report that ends none keep them.
    follow_state(db, &id, Some(AgentState::Working), AgentState::Idle, true);
    follow_state(db, &id, Some(AgentState::Idle), AgentState::Idle, false);
    assert_eq!(get(&db.state(), &id), counted);
    follow_state(db, &id, Some(AgentState::Working), AgentState::Idle, false);
    assert_eq!(get(&db.state(), &id), None);
}

/// An agent the OOM killer ended counts its kills, and waits out its
/// backoff only while that lies ahead.
#[test]
fn an_asleep_agent_carries_its_kills_and_backoff() {
    let killed_at = UnixTime::from_seconds(1_000_000);
    let asleep = || Asleep::new(EndCause::OomKill, false);
    let thrice = OomKills {
        kills: 3,
        killed_at,
    };
    let restores_after = thrice.restores_after();
    let backing_off = thrice.asleep(asleep(), killed_at);
    assert_eq!(
        backing_off.oom_kills,
        Some(OomBackoff {
            kills: 3,
            until: Some(restores_after)
        })
    );
    let waited = thrice.asleep(asleep(), restores_after);
    assert_eq!(
        waited.oom_kills,
        Some(OomBackoff {
            kills: 3,
            until: None
        })
    );
}

/// Two kills, the last of which ended `execution`.
fn two_kills_ending(execution: &str) -> StoredKills {
    StoredKills {
        space_id: "space".into(),
        kills: 2,
        killed_at: UnixTime::from_seconds(1),
        execution: execution.into(),
    }
}

/// A kill counts once per execution it ended, after the kills counted.
#[test]
fn a_kill_counts_once_for_the_execution_it_ended() {
    let agent: ExecutionId = "agent".into();
    assert_eq!(counted(None, &agent), Some(1));
    assert_eq!(counted(Some(&two_kills_ending("agent")), &agent), None);
    assert_eq!(counted(Some(&two_kills_ending("earlier")), &agent), Some(3));
}

/// A restore after repeated kills is held by its backoff only while that
/// lies ahead.
#[test]
fn a_backoff_holds_the_restore_until_it_ends() {
    let twice = OomKills {
        kills: 2,
        killed_at: UnixTime::from_seconds(1_000_000),
    };
    let until = twice.restores_after();
    assert_eq!(
        twice.backoff_hold(twice.killed_at),
        Some(HeldBy::OomBackoff { kills: 2, until })
    );
    assert_eq!(twice.backoff_hold(until), None);
}
