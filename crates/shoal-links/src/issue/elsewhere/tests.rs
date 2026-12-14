use serde_json::json;
use shoal_core::refusal::Reason;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{hub::directory::Directory, links::issue::Claim, model::Actor};

use super::super::{Assignment, Sharing, workers::Claimant};
use crate::follow_ups::{FollowUp, FollowUps};
use crate::stand_in::{StandIn, service};

const ISSUE: &str = "https://git.example.com/team/repo/issues/7";

fn issue() -> ItemRef {
    ISSUE.parse().unwrap()
}

/// A directory of machine `desktop`, named "Desktop", with `spaces`: each
/// an ID, the space above it and whether it works issue 7.
fn directory(spaces: &[(&str, Option<&str>, bool)]) -> Directory {
    let spaces: Vec<_> = (spaces.iter())
        .map(|(id, parent, works)| {
            let items = match works {
                true => vec![json!({"url": ISSUE, "role": "assigned"})],
                false => Vec::new(),
            };
            json!({
                "machine": "desktop",
                "reported_at": 0,
                "id": id,
                "number": 9,
                "name": id,
                "status": "working",
                "parent": parent.unwrap_or(shoal_ids::space_ids::SpaceId::ROOT),
                "items": items,
            })
        })
        .collect();
    serde_json::from_value(json!({
        "machines": [{
            "id": "desktop", "number": 2, "kind": "machine", "name": "Desktop",
            "version": null, "joined_at": 0, "last_seen": null, "connected": true, "hub": false,
        }],
        "spaces": spaces,
    }))
    .unwrap()
}

/// What a sole claim of issue 7 by a new space below `parent` gives, with
/// the hub as `hub` gives it.
async fn claim(
    hub: Option<Result<Directory, String>>,
    parent: Option<&str>,
) -> anyhow::Result<Vec<String>> {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let links = service(root.path(), store, "");
    let daemon = StandIn {
        hub,
        ..StandIn::default()
    };
    let parent = SpaceId::from(parent.unwrap_or(SpaceId::ROOT));
    let claimant = Claimant::Below(&parent);
    let url = issue();
    let checked = links.check_claim_elsewhere(&daemon, &url, claimant, Claim::Sole);
    checked.await.map(|elsewhere| elsewhere.warnings)
}

#[tokio::test]
async fn remote_and_pooled_plans_refuse_duplicate_planning_but_allow_implementation() {
    let mut fixture = crate::stand_in::fixture::Fixture::new("").await;
    for pooled in [false, true] {
        let mut hub = directory(&[("planner", None, false)]);
        hub.spaces[0].space.planning = Some(issue());
        if pooled {
            hub.pooled = std::mem::take(&mut hub.spaces);
        }
        fixture.daemon.hub = Some(Ok(hub));
        let parent = SpaceId::root();
        let error = fixture
            .links
            .check_new_plan(&fixture.daemon, &issue(), &parent, Claim::Sole)
            .await
            .unwrap_err();
        assert_eq!(Reason::of(&error), Some(Reason::IssueWorked));
        fixture
            .links
            .check_new_plan(&fixture.daemon, &issue(), &parent, Claim::Shared)
            .await
            .unwrap();
        fixture
            .links
            .check_new_claim(&fixture.daemon, &issue(), &parent, Claim::Sole)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_space_of_another_machine_refuses_a_sole_claim_naming_its_machine() {
    let hub = Some(Ok(directory(&[("remote", None, true)])));

    let error = claim(hub, None).await.unwrap_err();

    assert_eq!(Reason::of(&error), Some(Reason::IssueWorked));
    assert!(
        error.to_string().contains("\"remote\" on Desktop"),
        "{error:#}"
    );
}

#[tokio::test]
async fn a_space_above_the_claimant_on_another_machine_never_counts() {
    let spaces = [("top", None, true), ("middle", Some("top"), false)];
    let hub = Some(Ok(directory(&spaces)));

    assert!(claim(hub, Some("middle")).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_sibling_on_another_machine_counts() {
    let spaces = [("parent", None, false), ("sibling", Some("parent"), true)];
    let hub = Some(Ok(directory(&spaces)));

    assert!(claim(hub, Some("parent")).await.is_err());
}

#[tokio::test]
async fn a_hub_that_cannot_be_reached_lets_the_claim_go_ahead_with_a_warning() {
    let hub = Some(Err("link down".to_owned()));

    let warnings = claim(hub, None).await.unwrap();

    assert!(warnings[0].contains("cannot be reached"), "{warnings:?}");
}

#[tokio::test]
async fn a_space_above_a_remote_parent_never_counts_against_a_new_space_below_it() {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    // `top` runs here and works the issue; `middle`, below it, runs on
    // another machine; the new space goes below `middle`.
    (store.write(|db| {
        shoal_store::test_support::seeds::ready_workspace(db, "repo", "top", "top")?;
        crate::issue::details::link(db, &SpaceId::from("top"), ISSUE);
        Ok(())
    }))
    .await
    .unwrap();
    let links = service(root.path(), store, "");
    let daemon = StandIn {
        hub: Some(Ok(directory(&[("middle", Some("top"), false)]))),
        ..StandIn::default()
    };
    let middle = SpaceId::from("middle".to_owned());

    let checked = (links.check_new_claim(&daemon, &issue(), &middle, Claim::Sole)).await;

    checked.unwrap();
}

#[tokio::test]
async fn a_restored_space_below_a_remote_parent_shares_the_issue_with_no_space_above_it() {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    // `top` runs here and works the issue; `middle`, below it, runs on
    // another machine; `bottom`, below `middle`, runs here again.
    let bottom = SpaceId::from("bottom".to_owned());
    let seeded = bottom.clone();
    (store.write(move |db| {
        shoal_store::test_support::seeds::ready_workspace(db, "repo", "top", "top")?;
        crate::issue::details::link(db, &SpaceId::from("top"), ISSUE);
        shoal_store::test_support::seeds::ready_workspace(db, "repo", "bottom", "bottom")?;
        let middle = SpaceId::from("middle".to_owned());
        shoal_store::test_support::seeds::parent(db, &seeded, &middle)?;
        Ok(())
    }))
    .await
    .unwrap();
    let links = service(root.path(), store, "");
    let daemon = StandIn {
        hub: Some(Ok(directory(&[("middle", Some("top"), false)]))),
        ..StandIn::default()
    };
    let restored = Assignment {
        title: None,
        assigner: Actor::User,
        origin: crate::assignment::Origin::Existing,
        sharing: Sharing::Carried { prs: Vec::new() },
    };

    let url = issue();

    let elsewhere = (links.claim_elsewhere(&daemon, &bottom, &url, &restored)).await;
    let line = elsewhere.unwrap().line;
    let assigned = links.persist_issue_assignment(&daemon, &bottom, &url, restored, line);

    // It tells no space that it shares the issue.
    let (_, follow_ups) = assigned.await.unwrap();
    let started = FollowUp::StartWatches(bottom, vec![url]);
    assert_eq!(follow_ups, FollowUps::call(started));
}

#[tokio::test]
async fn an_issue_s_workers_span_machines_besides_the_viewer_s_line() {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    // `viewer` runs here below `lead`, which runs on another machine and
    // works the issue; so do `here`, beside it, and `remote`, elsewhere.
    let viewer = SpaceId::from("viewer".to_owned());
    let seeded = viewer.clone();
    (store.write(move |db| {
        shoal_store::test_support::seeds::ready_workspace(db, "repo", "here", "here")?;
        crate::issue::details::link(db, &SpaceId::from("here"), ISSUE);
        shoal_store::test_support::seeds::ready_workspace(db, "repo", "viewer", "viewer")?;
        let lead = SpaceId::from("lead".to_owned());
        shoal_store::test_support::seeds::parent(db, &seeded, &lead)?;
        Ok(())
    }))
    .await
    .unwrap();
    let links = service(root.path(), store, "");
    let spaces = [("lead", None, true), ("remote", None, true)];
    let daemon = StandIn {
        hub: Some(Ok(directory(&spaces))),
        ..StandIn::default()
    };

    let workers = (links.issue_workers(&daemon, &issue(), Claimant::Space(&viewer))).await;

    let ids: Vec<_> = (workers.unwrap().into_iter())
        .map(|worker| worker.id.to_string())
        .collect();
    assert_eq!(ids, ["here", "remote"]);
}
