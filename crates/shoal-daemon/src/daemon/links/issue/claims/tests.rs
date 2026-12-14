use crate::daemon::scope::Caller;
use std::sync::Arc;

use shoal_core::refusal::Reason;
use shoal_links::issue::Assignment;
use shoal_protocol::{
    alerts::AlertKind,
    model::{LinkedItem, SpaceLinks},
    space_names::SpaceSelector,
};

use crate::daemon::{
    Manager,
    links::issue::test_support::Fixture,
    starts::{Opening, Preparing},
};
use crate::model::{Actor, Workspace};
use crate::protocol::operations::WorkspaceStart;

/// The fixture's workspaces of `names`, the first of which works issue 7.
async fn worked(names: &[&str]) -> Fixture {
    let fixture = Fixture::new(names, &[], "").await;
    fixture.link(&fixture.workspaces[0]).await;
    fixture
}

/// The unread alerts of `workspace`'s agent about a shared issue.
async fn told(manager: &Manager, workspace: &Workspace) -> Vec<String> {
    let unread = manager
        .agents
        .agent_messages(manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    (unread.into_iter())
        .filter(|alert| alert.kind == AlertKind::IssueShared)
        .map(|alert| alert.message)
        .collect()
}

/// The user's unread alerts about a shared issue.
async fn users(manager: &Manager) -> Vec<String> {
    let unread = manager.notifications.list(true, 50).await.unwrap();
    (unread.into_iter())
        .filter(|alert| alert.kind == AlertKind::IssueShared)
        .map(|alert| alert.message)
        .collect()
}

#[tokio::test]
async fn a_second_space_is_refused_naming_the_worker() {
    let fixture = worked(&["first", "second"]).await;
    let second = &fixture.workspaces[1];

    let refused = (fixture.claim(&second.id, Assignment::sole(Actor::Agent))).await;

    let error = refused.unwrap_err();
    assert_eq!(Reason::of(&error), Some(Reason::IssueWorked));
    assert!(error.to_string().contains("\"first\""), "{error:#}");
    let links = fixture.manager.links.issue_registrations(&second.id).await;
    assert!(links.unwrap().is_empty());
}

#[tokio::test]
async fn a_shared_claim_tells_both_agents_and_the_user_once() {
    let fixture = worked(&["first", "second"]).await;
    let [first, second] = &fixture.workspaces[..] else {
        unreachable!()
    };

    fixture.link_shared(second).await;

    let manager = &fixture.manager;
    let (mine, theirs) = (told(manager, second).await, told(manager, first).await);
    assert!(
        mine[0].contains("\"first\"") && mine[0].contains("--yes"),
        "{mine:?}"
    );
    assert!(theirs[0].contains("\"second\""), "{theirs:?}");
    assert_eq!(users(manager).await.len(), 1);
    let registered = manager.links.issue_registrations(&second.id).await.unwrap();
    let workers: Vec<_> = registered[0].workers.iter().map(|w| &w.id).collect();
    assert_eq!(workers, [&first.id]);
}

#[tokio::test]
async fn a_space_below_the_worker_takes_the_issue_on() {
    let fixture = worked(&["first", "second"]).await;
    let [first, second] = &fixture.workspaces[..] else {
        unreachable!()
    };
    let (child, parent) = (second.id.clone(), first.id.clone());
    (fixture.manager.store)
        .write(move |db| shoal_store::test_support::seeds::parent(db, &child, &parent))
        .await
        .unwrap();

    fixture.link(second).await;

    assert!(told(&fixture.manager, first).await.is_empty());
}

#[tokio::test]
async fn a_done_space_works_the_issue_no_more() {
    let fixture = worked(&["first", "second"]).await;
    let first = fixture.workspaces[0].id.clone();
    (fixture.manager.store)
        .write(move |db| shoal_spaces::spaces::done::record_done(db, &first))
        .await
        .unwrap();

    fixture.link(&fixture.workspaces[1]).await;
}

#[tokio::test]
async fn a_restore_links_the_issue_again_and_tells_both() {
    let fixture = worked(&["first", "second"]).await;
    let [first, second] = &fixture.workspaces[..] else {
        unreachable!()
    };
    let host = &fixture.server.host;
    let item = |url: String| LinkedItem {
        url: url.parse().unwrap(),
        title: None,
    };
    let pr = format!("http://{host}/team/repo/pulls/8");
    let links = SpaceLinks {
        issues: vec![item(format!("http://{host}/team/repo/issues/7"))],
        prs: vec![item(pr.clone())],
        ..SpaceLinks::default()
    };

    let manager = &fixture.manager;
    let warnings = (manager.links)
        .relink_space(&**manager, &second.id, &links, Caller::root())
        .await;

    assert!(warnings.is_empty(), "{warnings:?}");
    let theirs = told(manager, first).await;
    assert!(theirs[0].contains("restore"), "{theirs:?}");
    // The PR the restore links after the issue is named already.
    assert!(theirs[0].contains(&pr), "{theirs:?}");
}

#[tokio::test]
async fn a_refused_start_records_no_space() {
    let fixture = worked(&["first"]).await;
    let manager: &Arc<Manager> = &fixture.manager;
    let opening = Opening {
        start: WorkspaceStart::Name("7-bug".into()),
        base: None,
        new: Default::default(),
        parent: shoal_ids::space_ids::SpaceId::root(),
    };
    let preparing = Preparing {
        issue: Some("7".parse().unwrap()),
        claim: Default::default(),
        pr: None,
        agent: None,
        waiting: None,
        queue_entry: None,
        blockers: Default::default(),
        unfollowed: false,
        env: None,
    };

    let daemon = manager.daemon();
    let started = manager.spaces.start_workspace(
        &daemon,
        (&fixture.repository.id).into(),
        opening,
        preparing,
        Caller::root(),
    );

    let error = started.await.unwrap_err();
    assert_eq!(Reason::of(&error), Some(Reason::IssueWorked));
    assert_eq!(manager.spaces.list_workspaces().await.unwrap().len(), 1);
}
