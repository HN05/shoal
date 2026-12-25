use super::*;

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
    assert!(!record(db, &id, &"first".into(), at));
    assert!(record(db, &id, &"second".into(), at));
    let counted = Some(OomKills {
        kills: 2,
        killed_at: at,
    });
    assert_eq!(get(&db.state(), &id), counted);
    follow_state(db, &id, Some(AgentState::Working), AgentState::Idle, true);
    follow_state(db, &id, Some(AgentState::Idle), AgentState::Idle, false);
    assert_eq!(get(&db.state(), &id), counted);
    follow_state(db, &id, Some(AgentState::Working), AgentState::Idle, false);
    assert_eq!(get(&db.state(), &id), None);
}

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

fn two_kills_ending(execution: &str) -> StoredKills {
    StoredKills {
        space_id: "space".into(),
        kills: 2,
        killed_at: UnixTime::from_seconds(1),
        execution: execution.into(),
    }
}

#[test]
fn a_kill_counts_once_for_the_execution_it_ended() {
    let agent: ExecutionId = "agent".into();
    assert_eq!(counted(None, &agent), Some(1));
    assert_eq!(counted(Some(&two_kills_ending("agent")), &agent), None);
    assert_eq!(counted(Some(&two_kills_ending("earlier")), &agent), Some(3));
}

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
