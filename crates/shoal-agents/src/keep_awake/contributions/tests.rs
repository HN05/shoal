use shoal_protocol::space_names::SpaceSelector;
use shoal_store::Key;
use shoal_store::agent_queue::EntryState;
use shoal_store::kinds::Kind;
use shoal_store::space_records::SpaceKind;

use super::*;
use crate::queue::{blockers, store::seeds};
use crate::{
    stand_in::Fixture,
    state::{BlockerKind, QueueKind},
};

async fn report(fixture: &Fixture, id: &SpaceId, state: AgentState) {
    let space = SpaceSelector::id(id);
    (fixture.agents)
        .set_agent_state(&*fixture.daemon, &space, state, None, None)
        .await
        .unwrap();
}

/// What `following` keeps after the changes so far, which a full read of
/// every space must match.
async fn kept(fixture: &Fixture, following: &mut Following) -> Contributions {
    let agents = &fixture.agents;
    let kept = following.current(agents).await.unwrap().clone();
    let full = Following::new(agents)
        .current(agents)
        .await
        .unwrap()
        .clone();
    assert_eq!(kept, full);
    kept
}

/// Record a launch of the agent of `space` that waits in the queue, which a
/// package would carry to another machine.
async fn queue_launch(fixture: &Fixture, space: &SpaceId) {
    let space = space.clone();
    (fixture.agents.store)
        .write(move |db| {
            let launch = seeds::QueueEntry {
                repository: Some("repo".into()),
                space: Some(space),
                ..seeds::QueueEntry::new("launch", QueueKind::Launch, EntryState::Queued)
            };
            let entry = serde_json::json!({"name": "launch", "agent": "codex", "created_at": 0});
            let record = serde_json::json!({
                "kind": "launch", "entry": entry, "plan": {"launch": {}}, "env": {},
            });
            seeds::queue_entry_with(db, &launch, record)
        })
        .await
        .unwrap();
}

/// Record that the queued launch waits for `blocker`, or that it no longer
/// does.
async fn set_blocker(fixture: &Fixture, (kind, target): (BlockerKind, &'static str), on: bool) {
    (fixture.agents.store)
        .write(move |db| {
            match on {
                true => blockers::records::add(db, &"launch".into(), kind, target),
                false => blockers::records::forget(db, kind, target),
            }
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn kept_contributions_match_a_full_read_through_turns_launches_blockers_and_removals() {
    let fixture = Fixture::new().await;
    let working = fixture.workspace("working").await.id;
    let launching = fixture.workspace("launching").await.id;
    let mut following = Following::new(&fixture.agents);
    assert_eq!(
        kept(&fixture, &mut following).await,
        Contributions::default()
    );
    report(&fixture, &working, AgentState::Working).await;
    assert!(kept(&fixture, &mut following).await.has(Work::Turns));
    report(&fixture, &working, AgentState::Idle).await;
    let contributions = kept(&fixture, &mut following).await;
    assert!(!contributions.has(Work::TurnsAndWatches));
    queue_launch(&fixture, &launching).await;
    let contributions = kept(&fixture, &mut following).await;
    assert!(contributions.has_work_to_hand_over() && !contributions.has(Work::Turns));
    // A launch that waits for another of this machine's stays here until
    // that one starts, which clears the blocker alone.
    let blocker = (BlockerKind::Launch, "local-entry");
    set_blocker(&fixture, blocker, true).await;
    assert!(!kept(&fixture, &mut following).await.has_work_to_hand_over());
    set_blocker(&fixture, blocker, false).await;
    assert!(kept(&fixture, &mut following).await.has_work_to_hand_over());
    report(&fixture, &working, AgentState::Working).await;
    assert!(kept(&fixture, &mut following).await.has(Work::Turns));
    // The last space that contributes each leaves.
    fixture.remove(&working).await;
    assert!(!kept(&fixture, &mut following).await.has(Work::Turns));
    fixture.remove(&launching).await;
    assert_eq!(
        kept(&fixture, &mut following).await,
        Contributions::default()
    );
}

#[tokio::test]
async fn a_change_rereads_only_the_spaces_it_affects() {
    let fixture = Fixture::new().await;
    let (changed, other) = (
        fixture.workspace("changed").await.id,
        fixture.workspace("other").await.id,
    );
    report(&fixture, &changed, AgentState::Working).await;
    // A contribution the store does not hold shows whether a space was read.
    let mut kept = Contributions::default();
    let stale = Contribution {
        working: true,
        ..Contribution::default()
    };
    kept.set(other.clone(), stale);
    let changes = Changes::Keys([(SpaceKind::NAME, Key::new(changed.as_str()))].into());
    let records = fixture.agents.records.clone();
    let own = fixture.agents.own_agents().await.unwrap();
    let read = move |db: &Read| refreshed(db, &*records, &own, Some(kept), Some(changes));
    let refreshed = fixture.agents.store.read(read).await.unwrap();
    assert_eq!(refreshed.working, [changed, other].into());
}

#[test]
fn the_log_names_the_spaces_of_each_contribution() {
    let mut contributions = Contributions::default();
    assert_eq!(contributions.to_string(), "no space");
    let watching = Contribution {
        watching: true,
        ..Contribution::default()
    };
    contributions.set("b".into(), watching);
    contributions.set("c".into(), watching);
    let working = Contribution {
        working: true,
        handing: true,
        ..Contribution::default()
    };
    contributions.set("a".into(), working);
    assert_eq!(
        contributions.to_string(),
        "working a; watching b, c; handing a"
    );
}
