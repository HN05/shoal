use serde_json::json;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{hub::pool::CarriedLogin, space_names::SpaceName};

use super::Left;
use crate::issue::assignees::tests::{AGENT_TOKEN, Fixture, USER};

/// Pooled issues as records keep them.
pub(super) fn issues() -> Vec<super::StoredPooledIssue> {
    vec![super::StoredPooledIssue {
        space_id: SpaceId::from("2c1b8e0e-7a8a-4d0e-9a51-55f3c1bd7a10"),
        url: "https://forge.example/team/repo/issues/12".to_owned(),
        origin: Some("forge.example/team/repo".to_owned()),
        assignee: Some("Octocat".to_owned()),
        granted: true,
    }]
}

/// The config that assigns both the user's login and the agent account.
const BOTH: &str = "[issue]\nassign = \"both\"\n";

/// The pooled space the tests keep.
fn pooled() -> SpaceId {
    SpaceId::from("7f1c2a5e-1111-4b2c-8d3e-000000000001")
}

fn name() -> SpaceName {
    "pooled".parse().unwrap()
}

/// Issue 7 of the fixture's forge.
fn issue(fixture: &Fixture) -> ItemRef {
    format!("http://{}/team/repo/issues/7", fixture.server.host)
        .parse()
        .unwrap()
}

/// Keep issue 7 for a start that waits in the pool, as the hub's
/// transaction does, and settle its assignees.
async fn pool(fixture: &Fixture) {
    let (space, url) = (pooled(), issue(fixture));
    (fixture.links.store)
        .write(move |tx| {
            super::pool(tx, &space, &[url], None);
            Ok(())
        })
        .await
        .unwrap();
    let (space, name) = (pooled(), name());
    let settled = (fixture.links).settle_pooled_assignees(&fixture.daemon, &space, &name);
    settled.await;
}

/// Grant the pooled start, returning what its grant carries.
async fn grant(fixture: &Fixture) -> Vec<CarriedLogin> {
    (fixture.links.store)
        .write(|tx| Ok(super::grant(tx, &pooled())))
        .await
        .unwrap()
}

/// Take the start out of the pool without a claim, and settle what it
/// left.
async fn leave(fixture: &Fixture) {
    let left: Left = (fixture.links.store)
        .write(|tx| Ok(super::leave(tx, &pooled())))
        .await
        .unwrap();
    let (space, name) = (pooled(), name());
    let released = (fixture.links).release_pooled_assignees(&fixture.daemon, &space, &name, left);
    released.await;
}

async fn hand_over(fixture: &Fixture) {
    (fixture.links.store)
        .write(|tx| {
            super::hand_over(tx, &pooled());
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_pooled_start_assigns_its_issue_as_a_queued_agent_does() {
    let fixture = Fixture::start(&[], BOTH, AGENT_TOKEN).await;
    pool(&fixture).await;
    assert_eq!(
        fixture.changes(),
        [json!(["shoal-user"]), json!(["shoal-user", "shoal-agent"])]
    );
}

#[tokio::test]
async fn leaving_the_pool_takes_back_what_the_start_added() {
    let fixture = Fixture::start(&["ann"], BOTH, AGENT_TOKEN).await;
    pool(&fixture).await;
    leave(&fixture).await;
    let changes = fixture.changes();
    assert_eq!(changes.last(), Some(&json!(["ann"])), "{changes:?}");
}

#[tokio::test]
async fn leaving_keeps_what_a_space_here_works() {
    let fixture = Fixture::start(&[], USER, "").await;
    fixture.link().await;
    pool(&fixture).await;
    leave(&fixture).await;
    // The space linked it first, so the start added nothing to take back.
    assert_eq!(fixture.changes(), [json!(["shoal-user"])]);
}

#[tokio::test]
async fn a_grant_carries_the_users_login_shoal_added() {
    let fixture = Fixture::start(&[], USER, "").await;
    pool(&fixture).await;
    let carried = grant(&fixture).await;
    let expected = CarriedLogin {
        url: issue(&fixture),
        login: "shoal-user".to_owned(),
    };
    assert_eq!(carried, [expected]);
}

#[tokio::test]
async fn a_granted_start_adds_no_login() {
    let fixture = Fixture::start(&[], USER, "").await;
    let (space, url) = (pooled(), issue(&fixture));
    (fixture.links.store)
        .write(move |tx| {
            super::pool(tx, &space, &[url], None);
            Ok(())
        })
        .await
        .unwrap();
    assert!(grant(&fixture).await.is_empty());
    let (space, name) = (pooled(), name());
    let settled = (fixture.links).settle_pooled_assignees(&fixture.daemon, &space, &name);
    settled.await;
    assert!(fixture.changes().is_empty());
}

#[tokio::test]
async fn a_handed_over_start_leaves_its_assignees_to_the_claimer() {
    let fixture = Fixture::start(&[], BOTH, AGENT_TOKEN).await;
    pool(&fixture).await;
    hand_over(&fixture).await;
    let state = fixture.links.store.state();
    let url = issue(&fixture);
    assert!(!crate::issue::agents::agent_assigned_here(
        &state,
        url.url()
    ));
    assert!(crate::issue::assignees::shoal_assignments(&state, &[&url]).is_empty());
    // Nothing here settles the issue any longer, so a later settle leaves it.
    leave(&fixture).await;
    assert_eq!(fixture.changes().len(), 2);
}

#[tokio::test]
async fn a_claimer_that_assigns_no_user_takes_back_the_login_it_took_on() {
    let none = "[issue]\nassign = \"none\"\n";
    let fixture = Fixture::start(&["shoal-user"], none, "").await;
    fixture.link().await;
    let carried = vec![CarriedLogin {
        url: issue(&fixture),
        login: "shoal-user".to_owned(),
    }];
    let space = fixture.workspace.id.clone();
    let taken = (fixture.links).take_on_pooled_assignees(&space, carried);
    taken.await.unwrap();
    fixture.unlink().await;
    assert_eq!(fixture.changes(), [json!([])]);
}

#[tokio::test]
async fn a_claimer_that_no_longer_links_the_issue_releases_the_login() {
    let fixture = Fixture::start(&["shoal-user"], USER, "").await;
    let carried = vec![CarriedLogin {
        url: issue(&fixture),
        login: "shoal-user".to_owned(),
    }];
    let space = fixture.workspace.id.clone();
    let taken = (fixture.links).take_on_pooled_assignees(&space, carried);
    taken.await.unwrap();
    assert_eq!(fixture.changes(), [json!([])]);
}
