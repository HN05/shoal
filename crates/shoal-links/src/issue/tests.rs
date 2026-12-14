use shoal_forge_types::items::link::LinkKind;
use shoal_store::{Store, test_support::seeds};

use super::*;
use crate::stand_in::{StandInRecords, ready_marks::Unmarked, record, service_over};

const ISSUE: &str = "https://forge.example/team/repo/issues/7";

/// The links' service over a temporary store with a workspace, and the
/// workspace's ID.
async fn workspace(root: &tempfile::TempDir) -> (Store, Arc<Links>, SpaceId) {
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let workspace =
        shoal_protocol::test_support::workspace("workspace", "repo", "fix", root.path());
    record(&store, &workspace).await;
    // Unlinking forgets the ready marks the space holds on the issue.
    let records = StandInRecords {
        ready_marks: Box::new(Unmarked),
        ..StandInRecords::default()
    };
    let links = service_over(root.path(), store.clone(), "", records);
    (store, links, workspace.id)
}

fn issue() -> ItemRef {
    ItemRef::parse_kind(LinkKind::Issue, ISSUE).unwrap()
}

#[tokio::test]
async fn unlinking_an_issue_wakes_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let (store, links, id) = workspace(&root).await;
    let follow_ups = store
        .write(move |tx| {
            let assignment = Assignment::sole(Actor::User);
            drop(links.assign(
                tx,
                &id,
                &issue(),
                (&assignment, &HashSet::new()),
                &OwnAgents::new([id.clone()], []),
            )?);
            let (_, follow_ups) = links.unlink(tx, &id, None)?;
            let pending = crate::assignment::pending::items(&tx.state(), &id);
            assert!(pending.is_empty(), "{pending:?}");
            Ok(follow_ups)
        })
        .await
        .unwrap();
    assert_eq!(follow_ups, FollowUps::wake(Wake::Cleanup));
}

#[tokio::test]
async fn assigning_an_issue_starts_its_watch() {
    let root = tempfile::tempdir().unwrap();
    let (store, links, id) = workspace(&root).await;
    let owned = id.clone();
    let follow_ups = store
        .write(move |tx| {
            let assignment = Assignment::sole(Actor::User);
            let (_, follow_ups) = links.assign(
                tx,
                &owned,
                &issue(),
                (&assignment, &HashSet::new()),
                &OwnAgents::new([owned.clone()], []),
            )?;
            Ok(follow_ups)
        })
        .await
        .unwrap();
    let started = FollowUp::StartWatches(id.clone(), vec![issue()]);
    let expected = FollowUps::call(started).then(FollowUp::DeliverAssignment(id, issue()));
    assert_eq!(follow_ups, expected);
}

#[tokio::test]
async fn sharing_an_issue_another_space_works_tells_both_sides() {
    let root = tempfile::tempdir().unwrap();
    let (store, links, first) = workspace(&root).await;
    let second = SpaceId::from("second");
    let (claimer, other) = (second.clone(), first.clone());
    let (follow_ups, worker) = store
        .write(move |tx| {
            seeds::ready_workspace(tx, "repo", claimer.as_str(), "second")?;
            let sole = Assignment::sole(Actor::User);
            drop(links.assign(
                tx,
                &other,
                &issue(),
                (&sole, &HashSet::new()),
                &OwnAgents::default(),
            )?);
            let shared = Assignment {
                sharing: Sharing::Asked(Claim::Shared),
                ..Assignment::sole(Actor::User)
            };
            let (_, follow_ups) = links.assign(
                tx,
                &claimer,
                &issue(),
                (&shared, &HashSet::new()),
                &OwnAgents::new([claimer.clone()], []),
            )?;
            Ok((follow_ups, workers::space_worker(&tx.read(), &other)?))
        })
        .await
        .unwrap();
    let overlap = Overlap {
        id: second.clone(),
        url: issue(),
        others: vec![worker],
        sharing: Sharing::Asked(Claim::Shared),
    };
    let expected = FollowUps::call(FollowUp::StartWatches(second.clone(), vec![issue()]))
        .then(FollowUp::DeliverAssignment(second, issue()))
        .then(FollowUp::TellOverlaps(overlap));
    assert_eq!(follow_ups, expected);
}

#[tokio::test]
async fn association_is_persistent_idempotent_and_bound_to_the_origin() {
    use shoal_core::test_support::{git, global_config, repository};
    use shoal_protocol::{
        events::SpaceEvent, links::issue::Registration, space_names::SpaceSelector,
    };

    use crate::stand_in::StandIn;

    let root = tempfile::tempdir().unwrap();
    let path = repository(root.path(), "repo");
    git(&path, &["config", "protocol.allow", "never"]);
    git(
        &path,
        &["remote", "add", "origin", "https://github.com/team/repo"],
    );
    let open = async || {
        let store = shoal_store::test_support::unsynced_store_with(
            root.path().join("state.db"),
            crate::migrations::TESTED,
        )
        .await
        .unwrap();
        let records = StandInRecords {
            ready_marks: Box::new(Unmarked),
            ..StandInRecords::default()
        };
        (store.clone(), service_over(root.path(), store, "", records))
    };
    let (store, links) = open().await;
    let workspace = shoal_protocol::test_support::workspace("workspace", "repo", "issue", &path);
    record(&store, &workspace).await;
    let daemon = StandIn {
        workspaces: vec![workspace.clone()],
        config: Some(global_config("")),
        ..StandIn::default()
    };
    let selector = SpaceSelector::id(&workspace.id);
    let set = |links: &Arc<Links>, input: &str, assignment| {
        let (links, input) = (links.clone(), input.parse().unwrap());
        let (daemon, selector) = (&daemon, &selector);
        async move { links.set_issue(daemon, selector, &input, assignment).await }
    };
    let url = "https://github.com/team/repo/issues/316";
    set(&links, url, Assignment::sole(Actor::User))
        .await
        .unwrap();
    let titled = Assignment {
        title: Some("Show titles".into()),
        ..Assignment::sole(Actor::User)
    };
    set(&links, "316", titled).await.unwrap();
    set(&links, "316", Assignment::sole(Actor::User))
        .await
        .unwrap();
    let links_of_space =
        |store: &Store| crate::linked::space_links(&store.state(), &workspace.id).unwrap();
    let linked = links_of_space(&store);
    let issue = linked.issue().unwrap();
    assert_eq!(issue.url.url(), url);
    assert_eq!(issue.title.as_deref(), Some("Show titles"));
    let events = async |store: &Store| {
        let id = workspace.id.clone();
        let read = move |db: &shoal_store::Read<'_>| {
            shoal_store::test_support::journal::space_events(db, &id)
        };
        store.read(read).await
    };
    let journaled = events(&store).await.unwrap();
    let linked: Vec<_> = (journaled.into_iter())
        .filter_map(|details| match details.event {
            SpaceEvent::Linked { link } => Some(link),
            _ => None,
        })
        .collect();
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0].kind, LinkKind::Issue);
    assert_eq!(linked[0].url, url);
    // A second issue joins the first.
    set(&links, "317", Assignment::sole(Actor::User))
        .await
        .unwrap();
    let elsewhere = "https://github.com/other/repo/issues/316";
    assert!(
        set(&links, elsewhere, Assignment::sole(Actor::User))
            .await
            .is_err()
    );
    store.shutdown().await;

    let (store, links) = open().await;
    let numbers = |issues: &[Registration]| -> Vec<u64> {
        (issues.iter())
            .map(|issue| issue.url.number().get())
            .collect()
    };
    let registrations = async || links.issue_registrations(&workspace.id).await.unwrap();
    assert_eq!(numbers(&registrations().await), [316, 317]);
    let clear = |input: Option<&str>| {
        let input = input.map(|input| input.parse().unwrap());
        let (links, daemon, selector) = (links.clone(), &daemon, &selector);
        async move { links.clear_issue(daemon, selector, input.as_ref()).await }
    };
    assert!(clear(Some("318")).await.is_err());
    // Unlinking one issue keeps the others.
    clear(Some("316")).await.unwrap();
    let unlinked = (events(&store).await.unwrap().into_iter())
        .any(|details| matches!(&details.event, SpaceEvent::Unlinked { link } if link.url == url));
    assert!(unlinked);
    assert_eq!(numbers(&registrations().await), [317]);
    assert!(links_of_space(&store).issues[0].title.is_none());
    // An issue linked again comes after those still assigned.
    set(&links, "316", Assignment::sole(Actor::User))
        .await
        .unwrap();
    assert_eq!(numbers(&registrations().await), [317, 316]);
    clear(None).await.unwrap();
    assert!(registrations().await.is_empty());
    store.shutdown().await;
}
