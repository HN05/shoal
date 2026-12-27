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
async fn a_shared_link_commits_its_alerts_before_any_follow_up() {
    use shoal_forge_types::items::{link::LinkKind, reference::ItemRef};
    use shoal_links::issue::Sharing;
    use shoal_protocol::links::issue::Claim;
    use shoal_store::tree::{OwnAgents, TrackedAgents};

    let fixture = worked(&["first", "second"]).await;
    let [first, second] = &fixture.workspaces[..] else {
        unreachable!()
    };
    let url = format!("http://{}/team/repo/issues/7", fixture.server.host);
    let issue = ItemRef::parse_kind(LinkKind::Issue, &url).unwrap();
    let (links, id) = (fixture.manager.links.clone(), second.id.clone());
    let follow_ups = (fixture.manager.store)
        .write(move |tx| {
            let shared = Assignment {
                sharing: Sharing::Asked(Claim::Shared),
                ..Assignment::sole(Actor::Agent)
            };
            let agents = (&OwnAgents::default(), &TrackedAgents::default());
            let line = std::collections::HashSet::new();
            let (_, follow_ups) = links.assign(tx, &id, &issue, (&shared, &line), agents)?;
            Ok(follow_ups)
        })
        .await
        .unwrap();
    // A daemon that stops once the link commits runs none of them.
    drop(follow_ups);

    let manager = &fixture.manager;
    assert_eq!(told(manager, second).await.len(), 1);
    assert_eq!(told(manager, first).await.len(), 1);
    assert_eq!(users(manager).await.len(), 1);
}

#[tokio::test]
async fn a_job_step_shares_no_issue_and_so_tells_no_one() {
    let fixture = worked(&["first", "job"]).await;
    let ([first, job], manager) = (&fixture.workspaces[..], &fixture.manager) else {
        unreachable!()
    };
    let below = job.id.clone();
    (manager.store)
        .write(move |tx| {
            let system = shoal_ids::space_ids::SpaceId::system();
            shoal_store::test_support::seeds::parent(tx, &below, &system)
        })
        .await
        .unwrap();
    let shared = Assignment {
        sharing: shoal_links::issue::Sharing::Asked(shoal_protocol::links::issue::Claim::Shared),
        ..Assignment::sole(Actor::Agent)
    };

    let refused = fixture.claim(&job.id, shared).await.unwrap_err();

    assert!(
        refused.to_string().contains("machine's own work"),
        "{refused:#}"
    );
    assert!(told(manager, first).await.is_empty());
    assert!(users(manager).await.is_empty());
}

#[tokio::test]
async fn a_chat_that_shares_the_issue_tells_both_agents() {
    let fixture = worked(&["first"]).await;
    let manager = &fixture.manager;
    let repository = Some(&fixture.repository);
    let chat = crate::daemon::test_support::chat(manager, "talk", "chat", repository, None).await;
    let shared = Assignment {
        sharing: shoal_links::issue::Sharing::Asked(shoal_protocol::links::issue::Claim::Shared),
        ..Assignment::sole(Actor::Agent)
    };

    fixture.claim(&chat.id, shared).await.unwrap();

    let unread = (manager.agents)
        .agent_messages(&**manager, &SpaceSelector::id(&chat.id))
        .await
        .unwrap();
    let mine: Vec<_> = (unread.iter())
        .filter(|alert| alert.kind == AlertKind::IssueShared)
        .collect();
    assert_eq!(mine.len(), 1, "{unread:?}");
    let theirs = told(manager, &fixture.workspaces[0]).await;
    assert!(theirs[0].contains("\"talk\""), "{theirs:?}");
    assert_eq!(users(manager).await.len(), 1);
}

#[tokio::test]
async fn a_shared_coordinator_on_another_machine_hears_of_the_pair_once() {
    use shoal_hub::test_support::{held_calls, outbox_len, send_outbox};
    use shoal_protocol::hub::{
        link::Call,
        notices::{Fallback, Notice},
    };

    let fixture = worked(&["first", "second"]).await;
    let manager = &fixture.manager;
    crate::daemon::test_support::away_on_offline_machine(manager, None).await;
    // The hub's config replaced the fixture's, which names its forge.
    let host = &fixture.server.host;
    let config = format!(
        "[machine.hub]\nenabled = true\n[machine.forges.\"{host}\"]\ntype = \"forgejo\"\nuser_token = \"user\"\n"
    );
    crate::daemon::test_support::configure(manager, &config).await;
    let away = shoal_ids::space_ids::SpaceId::from("away".to_owned());
    let (first, second) = (&fixture.workspaces[0], &fixture.workspaces[1]);
    let (children, parent) = ([first.id.clone(), second.id.clone()], away.clone());
    (manager.store)
        .write(move |tx| {
            for child in &children {
                shoal_store::test_support::seeds::parent(tx, child, &parent)?;
            }
            Ok(())
        })
        .await
        .unwrap();

    fixture.link_shared(second).await;

    assert_eq!(outbox_len(&manager.store.state()), 1);
    assert!(users(manager).await.is_empty());
    send_outbox(&manager.hub, &**manager).await;
    let held = held_calls(&manager.store.state());
    let [
        (
            _,
            Call::DeliverNotice {
                notice: Notice::Event { told, fallback },
                ..
            },
        ),
    ] = held.as_slice()
    else {
        panic!("{held:?}");
    };
    assert_eq!(told.above, away);
    let about = told.about.as_ref().map(|about| &about.space);
    assert_eq!(about, Some(&second.id));
    assert_eq!(*fallback, Fallback::User);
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
