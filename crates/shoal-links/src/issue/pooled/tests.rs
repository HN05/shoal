use serde_json::json;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{hub::pool::CarriedLogin, space_names::SpaceName};

use super::Left;
use crate::issue::assignees::tests::{AGENT_TOKEN, Fixture, USER};

pub(super) fn issues() -> Vec<super::StoredPooledIssue> {
    vec![super::StoredPooledIssue {
        space_id: SpaceId::from("2c1b8e0e-7a8a-4d0e-9a51-55f3c1bd7a10"),
        url: "https://forge.example/team/repo/issues/12".to_owned(),
        origin: Some(shoal_protocol::repository::OriginKey::stored(
            "forge.example/team/repo",
        )),
        assignee: Some("Octocat".to_owned()),
        granted: true,
    }]
}

const BOTH: &str = "[issue]\nassign = \"both\"\n";

fn pooled() -> SpaceId {
    SpaceId::from("7f1c2a5e-1111-4b2c-8d3e-000000000001")
}

fn name() -> SpaceName {
    "pooled".parse().unwrap()
}

fn issue(fixture: &Fixture) -> ItemRef {
    format!("http://{}/team/repo/issues/7", fixture.server.host)
        .parse()
        .unwrap()
}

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

async fn grant(fixture: &Fixture) -> Vec<CarriedLogin> {
    (fixture.links.store)
        .write(|tx| Ok(super::grant(tx, &pooled())))
        .await
        .unwrap()
}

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
