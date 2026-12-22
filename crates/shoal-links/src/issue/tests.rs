use shoal_forge_types::items::link::LinkKind;
use shoal_protocol::alerts::AlertKind;
use shoal_store::{Store, test_support::seeds};

use super::*;
use crate::follow_ups::FollowUp;
use crate::stand_in::alerts::KeptAlerts;
use crate::stand_in::{StandInRecords, ready_marks::Unmarked, record, service_over};

const ISSUE: &str = "https://forge.example/team/repo/issues/7";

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
    let records = StandInRecords {
        ready_marks: Box::new(Unmarked),
        alerts: Box::new(KeptAlerts::default()),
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
                (&OwnAgents::new([id.clone()], []), &TrackedAgents::default()),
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
                (
                    &OwnAgents::new([owned.clone()], []),
                    &TrackedAgents::default(),
                ),
            )?;
            Ok(follow_ups)
        })
        .await
        .unwrap();
    let started = FollowUp::StartWatches(id.clone(), vec![issue()]);
    let expected = FollowUps::call(started).then(FollowUp::DeliverAssignment(id, issue()));
    assert_eq!(follow_ups, expected);
}

/// A write that links `ISSUE` to the space `first` alone, then to the space
/// `second` with `--yes`, as the daemon tracks the agents of `tracked`,
/// and returns what follows the second link.
fn share(
    links: &Links,
    tx: &Write<'_>,
    (first, second): (&SpaceId, &SpaceId),
    tracked: &[SpaceId],
) -> Result<FollowUps> {
    let agents = (&OwnAgents::default(), &TrackedAgents::of(tracked));
    let sole = Assignment::sole(Actor::User);
    drop(links.assign(tx, first, &issue(), (&sole, &HashSet::new()), agents)?);
    let shared = Assignment {
        sharing: Sharing::Asked(Claim::Shared),
        ..Assignment::sole(Actor::User)
    };
    let (_, follow_ups) = links.assign(tx, second, &issue(), (&shared, &HashSet::new()), agents)?;
    Ok(follow_ups)
}

fn messages(state: &shoal_store::State, recipient: Option<&SpaceId>) -> Vec<String> {
    let kept = crate::stand_in::alerts::kept(state, recipient).into_iter();
    (kept.filter(|(kind, _, _)| *kind == AlertKind::IssueShared))
        .map(|(_, _, message)| message)
        .collect()
}

#[tokio::test]
async fn sharing_an_issue_records_each_sides_alerts_with_the_link() {
    let root = tempfile::tempdir().unwrap();
    let (store, links, first) = workspace(&root).await;
    let second = SpaceId::from("second");
    let (claimer, other) = (second.clone(), first.clone());
    let (follow_ups, mine, theirs, users, linked) = store
        .write(move |tx| {
            seeds::ready_workspace(tx, "repo", claimer.as_str(), "second")?;
            let follow_ups = share(&links, tx, (&other, &claimer), &[])?;
            let state = tx.state();
            Ok((
                follow_ups,
                messages(&state, Some(&claimer)),
                messages(&state, Some(&other)),
                messages(&state, None),
                crate::linked::assigned_urls(&state, &claimer)?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(linked, [issue()]);
    assert!(mine.len() == 1 && mine[0].contains("--yes"), "{mine:?}");
    assert!(
        theirs.len() == 1 && theirs[0].contains("\"second\""),
        "{theirs:?}"
    );
    assert_eq!(users.len(), 1, "{users:?}");
    let alerted = FollowUps::alerted(shoal_daemon_base::notifications::Alerted {
        wakes: Wake::Messages.into(),
        user: true,
    });
    let expected = FollowUps::call(FollowUp::StartWatches(second, vec![issue()])).and(alerted);
    assert_eq!(follow_ups, expected);
}

#[tokio::test]
async fn repeating_a_shared_link_alerts_nobody_again() {
    let root = tempfile::tempdir().unwrap();
    let (store, links, first) = workspace(&root).await;
    let second = SpaceId::from("second");
    let (claimer, other) = (second.clone(), first.clone());
    let (follow_ups, theirs, users) = store
        .write(move |tx| {
            seeds::ready_workspace(tx, "repo", claimer.as_str(), "second")?;
            drop(share(&links, tx, (&other, &claimer), &[])?);
            let shared = Assignment {
                sharing: Sharing::Asked(Claim::Shared),
                ..Assignment::sole(Actor::User)
            };
            let agents = (&OwnAgents::default(), &TrackedAgents::default());
            let line = HashSet::new();
            let (_, follow_ups) = links.assign(tx, &claimer, &issue(), (&shared, &line), agents)?;
            let state = tx.state();
            Ok((
                follow_ups,
                messages(&state, Some(&other)),
                messages(&state, None),
            ))
        })
        .await
        .unwrap();
    let watched = FollowUps::call(FollowUp::StartWatches(second, vec![issue()]));
    assert_eq!(follow_ups, watched);
    assert_eq!((theirs.len(), users.len()), (1, 1), "{theirs:?} {users:?}");
}

#[tokio::test]
async fn sides_with_their_own_coordinators_alert_each() {
    let root = tempfile::tempdir().unwrap();
    let (store, links, first) = workspace(&root).await;
    let (lead, second) = (SpaceId::from("lead"), SpaceId::from("second"));
    let (leading, claimer, other) = (lead.clone(), second.clone(), first.clone());
    let (leads, users) = store
        .write(move |tx| {
            seeds::ready_workspace(tx, "repo", leading.as_str(), "lead")?;
            seeds::ready_workspace(tx, "repo", claimer.as_str(), "second")?;
            seeds::parent(tx, &claimer, &leading)?;
            drop(share(
                &links,
                tx,
                (&other, &claimer),
                std::slice::from_ref(&leading),
            )?);
            let state = tx.state();
            Ok((messages(&state, Some(&leading)), messages(&state, None)))
        })
        .await
        .unwrap();
    assert_eq!(leads.len(), 1, "{leads:?}");
    assert_eq!(users, leads);
}

#[tokio::test]
async fn a_rolled_back_link_leaves_no_alert() {
    let root = tempfile::tempdir().unwrap();
    let (store, links, first) = workspace(&root).await;
    let second = SpaceId::from("second");
    let (claimer, other) = (second.clone(), first.clone());
    let failed = store
        .write(move |tx| -> Result<()> {
            seeds::ready_workspace(tx, "repo", claimer.as_str(), "second")?;
            drop(share(&links, tx, (&other, &claimer), &[])?);
            anyhow::bail!("the disk is full")
        })
        .await;
    failed.unwrap_err();
    let state = store.state();
    assert!(crate::stand_in::alerts::kept(&state, None).is_empty());
    assert!(crate::stand_in::alerts::kept(&state, Some(&first)).is_empty());
    assert!(
        crate::linked::assigned_urls(&state, &first)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_space_that_refuses_its_alert_leaves_the_others() {
    let root = tempfile::tempdir().unwrap();
    let (store, _, first) = workspace(&root).await;
    let records = StandInRecords {
        ready_marks: Box::new(Unmarked),
        alerts: Box::new(KeptAlerts {
            refusing: HashSet::from([first.clone()]),
        }),
        ..StandInRecords::default()
    };
    let links = service_over(root.path(), store.clone(), "", records);
    let second = SpaceId::from("second");
    let (claimer, other) = (second.clone(), first.clone());
    let (theirs, mine) = store
        .write(move |tx| {
            seeds::ready_workspace(tx, "repo", claimer.as_str(), "second")?;
            drop(share(&links, tx, (&other, &claimer), &[])?);
            let state = tx.state();
            Ok((
                messages(&state, Some(&other)),
                messages(&state, Some(&claimer)),
            ))
        })
        .await
        .unwrap();
    assert!(theirs.is_empty(), "{theirs:?}");
    assert_eq!(mine.len(), 1, "{mine:?}");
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
    clear(Some("316")).await.unwrap();
    let unlinked = (events(&store).await.unwrap().into_iter())
        .any(|details| matches!(&details.event, SpaceEvent::Unlinked { link } if link.url == url));
    assert!(unlinked);
    assert_eq!(numbers(&registrations().await), [317]);
    assert!(links_of_space(&store).issues[0].title.is_none());
    set(&links, "316", Assignment::sole(Actor::User))
        .await
        .unwrap();
    assert_eq!(numbers(&registrations().await), [317, 316]);
    clear(None).await.unwrap();
    assert!(registrations().await.is_empty());
    store.shutdown().await;
}
