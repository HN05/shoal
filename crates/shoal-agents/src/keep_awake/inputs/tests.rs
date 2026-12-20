use shoal_protocol::space_names::SpaceSelector;
use shoal_store::test_support::seeds;

use super::*;
use crate::{stand_in::Fixture, state::AgentState};

async fn report(fixture: &Fixture, id: &SpaceId, state: AgentState) {
    let space = SpaceSelector::id(id);
    (fixture.agents)
        .set_agent_state(&*fixture.daemon, &space, state, None, None)
        .await
        .unwrap();
}

fn ids<const N: usize>(spaces: [&SpaceId; N]) -> HashSet<SpaceId> {
    spaces.into_iter().cloned().collect()
}

#[tokio::test]
async fn a_turn_affects_its_space_and_the_spaces_above_it_alone() {
    let fixture = Fixture::new().await;
    let parent = fixture.workspace("parent").await.id;
    let child = fixture.workspace("child").await.id;
    let sibling = fixture.workspace("sibling").await.id;
    fixture.place_below(&child, &parent).await;
    fixture.place_below(&sibling, &parent).await;
    let mut watch = watch(&fixture.agents);
    report(&fixture, &child, AgentState::Working).await;
    let changes = watch.drain().expect("the turn woke the watch");
    let affected = affected(&fixture.agents.store.state(), changes);
    let root = SpaceId::root();
    assert_eq!(affected, Some(ids([&child, &parent, &root])));
}

#[tokio::test]
async fn a_move_affects_the_spaces_above_it_before_and_after() {
    let fixture = Fixture::new().await;
    let (old, new, child) = (
        fixture.workspace("old").await.id,
        fixture.workspace("new").await.id,
        fixture.workspace("child").await.id,
    );
    fixture.place_below(&child, &old).await;
    let mut watch = watch(&fixture.agents);
    fixture.place_below(&child, &new).await;
    let changes = watch.drain().expect("the move woke the watch");
    let affected = affected(&fixture.agents.store.state(), changes);
    let root = SpaceId::root();
    assert_eq!(affected, Some(ids([&child, &old, &new, &root])));
}

#[tokio::test]
async fn an_unrelated_edit_leaves_the_watch_asleep() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("agent").await.id;
    let mut watch = watch(&fixture.agents);
    let id = workspace.clone();
    (fixture.agents.store)
        .write(move |db| seeds::set_workspace_error(db, &id, Some("setup failed")))
        .await
        .unwrap();
    assert_eq!(watch.drain(), None);
}

#[test]
fn lost_changes_combine_into_a_rebuild() {
    let key = |id: &str| (SpaceKind::NAME, Key::new(id));
    let first = Changes::Keys([key("a")].into());
    let second = Changes::Keys([key("b")].into());
    let both = combined(Some(first), second);
    assert_eq!(both, Changes::Keys([key("a"), key("b")].into()));
    assert_eq!(combined(Some(both), Changes::Rebuild), Changes::Rebuild);
}
