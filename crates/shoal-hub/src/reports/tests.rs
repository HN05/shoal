use serde_json::json;

use super::*;

fn summaries(spaces: &[(&str, &str)]) -> Sent {
    let summaries = (spaces.iter()).map(|(id, status)| {
        let summary: SpaceSummary = serde_json::from_value(json!({
            "id": id,
            "number": 1,
            "parent": SpaceId::root(),
            "name": id,
            "status": status,
        }))
        .unwrap();
        (summary.id.clone(), summary)
    });
    comparable(summaries.collect()).unwrap()
}

#[test]
fn a_report_carries_only_what_changed() {
    let before = summaries(&[
        ("same", "working"),
        ("changed", "working"),
        ("gone", "waiting"),
    ]);
    let after = summaries(&[
        ("same", "working"),
        ("changed", "waiting"),
        ("new", "working"),
    ]);
    let Some(Report::Changes { changed, removed }) = changes(&before, &after) else {
        panic!("expected changes");
    };
    let mut changed: Vec<String> = changed.iter().map(|space| space.id.to_string()).collect();
    changed.sort();
    assert_eq!(changed, ["changed", "new"]);
    assert_eq!(removed, [SpaceId::from("gone".to_owned())]);
    assert!(changes(&after, &after).is_none());
}

#[tokio::test]
async fn a_machine_whose_report_cannot_be_built_tells_the_hub_why() {
    use shoal_core::config::Config;

    use crate::stand_in::{self, StandIn};

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let own = hub.own_member().await.unwrap();
    let daemon = StandIn::unreadable_approvals("approval request 8.1 has an invalid record");
    let reported = hub.report_spaces(&daemon, Sink::Hub(own.clone())).await;
    assert!(reported.is_err());
    let unreported = hub.capacities.unreported(&own, None).unwrap();
    assert_eq!(unreported.failed, Unreportable::Report);
    assert!(
        unreported
            .error
            .contains("approval request 8.1 has an invalid record"),
        "{unreported}"
    );
}

#[tokio::test]
async fn a_space_is_listed_only_once_the_hub_took_its_report() {
    use shoal_core::config::Config;

    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, Config::default()).await;
    let id = SpaceId::from("parent".to_owned());
    tokio::time::pause();
    assert!(!hub.listed(&id).await);
    let report = async {
        tokio::task::yield_now().await;
        let read = hub.reported.begin();
        hub.reported
            .took(read, HashSet::from([id.clone()]), Renumbered::new());
    };
    let (listed, ()) = tokio::join!(hub.listed(&id), report);
    assert!(listed);
}

#[tokio::test]
async fn a_report_read_before_the_wait_does_not_list_the_space() {
    use shoal_core::config::Config;

    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, Config::default()).await;
    let id = SpaceId::from("parent".to_owned());
    let read = hub.reported.begin();
    hub.reported
        .took(read, HashSet::from([id.clone()]), Renumbered::new());
    tokio::time::pause();
    assert!(!hub.listed(&id).await);
}

#[tokio::test]
async fn a_move_waits_for_a_fresh_report_omitting_every_removed_space() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, shoal_core::config::Config::default()).await;
    let ids = [SpaceId::from("parent"), SpaceId::from("child")];
    tokio::time::pause();
    let before = hub.reported.begin();
    let stale = async {
        hub.reported.took(before, HashSet::new(), Renumbered::new());
        tokio::task::yield_now().await;
        hub.reported.begin();
        hub.reported.forget();
        tokio::task::yield_now().await;
        let current = hub.reported.begin();
        hub.reported
            .took(current, HashSet::from([ids[1].clone()]), Renumbered::new());
    };
    let (refused, ()) = tokio::join!(biased; hub.report_removals(&ids), stale);
    let error = refused.unwrap_err().to_string();
    assert!(error.contains("records stay here"), "{error}");

    let update = async {
        let read = hub.reported.begin();
        hub.reported.took(read, HashSet::new(), Renumbered::new());
    };
    let (confirmed, ()) = tokio::join!(biased; hub.report_removals(&ids), update);
    confirmed.unwrap();
}

#[test]
fn an_asked_report_goes_at_once_and_a_change_settles_first() {
    assert_eq!(settling(true), Duration::ZERO);
    assert_eq!(settling(false), SETTLE);
}

#[tokio::test]
async fn a_wait_for_a_listing_asks_for_a_report() {
    use shoal_core::config::Config;

    use crate::stand_in::{self, StandIn};

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let own = hub.own_member().await.unwrap();
    let (counted, _) = watch::channel(0);
    let (_agents, watched) = watch::channel(0);
    let daemon = std::sync::Arc::new(StandIn::reporting(watched, counted));
    let mut taken = hub.reported.taken.subscribe();
    let (_measuring, measured) = watch::channel(Measured::default());
    let mut reporting = tokio::spawn({
        let (hub, daemon) = (hub.clone(), daemon.clone());
        async move {
            let sink = Sink::Hub(own);
            hub.report_changes(&*daemon, &sink, measured).await
        }
    });
    while_reporting(&mut reporting, taken.changed())
        .await
        .unwrap();
    let first = taken.borrow_and_update().read;
    let waiting = tokio::spawn({
        let hub = hub.clone();
        async move { hub.listed(&SpaceId::from("absent".to_owned())).await }
    });
    while_reporting(&mut reporting, taken.changed())
        .await
        .unwrap();
    assert!(taken.borrow().read > first);
    waiting.abort();
    reporting.abort();
}

#[tokio::test]
async fn a_repository_registered_here_measures_the_capacity_again() {
    use shoal_core::config::Config;
    use shoal_protocol::model::Repository;

    use crate::stand_in::{self, Registered, StandIn};

    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, Config::default()).await;
    let own = hub.own_member().await.unwrap();
    let (counted, _) = watch::channel(0);
    let (agents, watched) = watch::channel(0);
    let daemon = std::sync::Arc::new(StandIn::reporting(watched, counted));
    let mut reported = hub.reported.taken.subscribe();
    let (_measuring, measured) = watch::channel(Measured::default());
    let mut reporting = tokio::spawn({
        let (hub, daemon) = (hub.clone(), daemon.clone());
        async move {
            let sink = Sink::Hub(own);
            hub.report_changes(&*daemon, &sink, measured).await
        }
    });
    while_reporting(&mut reporting, reported.changed())
        .await
        .unwrap();
    // Wait from before the change, so the wake counts however it notifies.
    let mut remeasured = std::pin::pin!(hub.remeasure.notified());
    remeasured.as_mut().enable();
    daemon.register(Registered {
        repository: Repository {
            id: "lone".into(),
            number: 1.into(),
            path: root.path().join("lone"),
            source: "https://example.com/owner/lone".into(),
            last_used: 0,
            name: Some("lone".into()),
            workspaces_dir: root.path().join("lone-workspaces"),
            contribution: false,
            shared_url: None,
        },
        local_config: None,
    });
    // Wake the report after registering, as the store write registering
    // makes does: a wake before it may read the registrations without it.
    agents.send_modify(|started| *started += 1);
    while_reporting(&mut reporting, remeasured).await;
    reporting.abort();
}

async fn while_reporting<T>(
    reporting: &mut tokio::task::JoinHandle<Result<()>>,
    wait: impl Future<Output = T>,
) -> T {
    let waiting = async {
        tokio::select! {
            waited = wait => waited,
            ended = reporting => panic!("the report ended: {ended:?}"),
        }
    };
    tokio::time::timeout(crate::stand_in::HANG, waiting)
        .await
        .expect("the wait outlasted the hang guard")
}

#[test]
fn a_space_settles_once_an_answer_lists_it_without_another_number() {
    let (space, other) = (SpaceId::from("space"), SpaceId::from("other"));
    let taken = |listed: &[&SpaceId], renumbered: &[(&SpaceId, u32)]| Taken {
        read: 1,
        spaces: Some(listed.iter().map(|id| (*id).clone()).collect()),
        renumbered: (renumbered.iter())
            .map(|(id, number)| ((*id).clone(), SpaceNumber::new(*number)))
            .collect(),
    };
    let number = SpaceNumber::new(1);
    assert!(!taken(&[&other], &[]).settles(&space, number), "not listed");
    assert!(taken(&[&space], &[(&other, 7)]).settles(&space, number));
    assert!(
        !taken(&[&space], &[(&space, 7)]).settles(&space, number),
        "a space here kept it from taking 7"
    );
    assert!(
        taken(&[&space], &[(&space, 1)]).settles(&space, number),
        "it took the number the answer gave it"
    );
}

#[tokio::test]
async fn an_offline_archive_claim_stays_in_reports_until_acknowledged_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let id = SpaceId::from("gone");
    {
        let hub = crate::stand_in::hub(&root, Default::default()).await;
        let joined = crate::test_support::joined("desk", false);
        hub.store
            .write(move |tx| crate::membership::save(tx, &joined))
            .await
            .unwrap();
        let daemon = crate::stand_in::StandIn::default();
        hub.claim_space(&daemon, &id).await.unwrap();
    }
    let hub = crate::stand_in::hub(&root, Default::default()).await;
    let held = hub.held().await.unwrap();
    assert_eq!(held.kept.restored, [id]);
    hub.acknowledge_restores(Vec::new(), 0, Default::default())
        .await
        .unwrap();
    assert_eq!(hub.held().await.unwrap().kept.restored, held.kept.restored);
    hub.acknowledge_restores(held.kept.restored, 0, Default::default())
        .await
        .unwrap();
    assert_eq!(
        hub.held().await.unwrap().kept.restored,
        Vec::<SpaceId>::new()
    );
}

#[tokio::test]
async fn a_completion_snapshot_before_a_restore_claim_cannot_release_dependents() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, Default::default()).await;
    let own = hub.own_member().await.unwrap();
    let daemon = crate::stand_in::StandIn::default();
    let id = SpaceId::from("archive");
    let report = async |held, heard| {
        hub.record_report(
            &daemon,
            (&own, Report::Whole(Vec::new()), 0),
            (held, None),
            heard,
        )
        .await
        .unwrap()
    };
    let before = report(Held::default(), None).await;
    let mut snapshot = Held::default();
    snapshot.kept.completed.push(id.clone());
    hub.record_restore_claim(&own, &id).await.unwrap();
    let stale = report(snapshot.clone(), Some(before.answered_in)).await;
    assert!(stale.refresh_completions);
    assert!(!crate::directory::records::completed_removal(
        &hub.store.state(),
        &id
    ));
    let first = report(snapshot.clone(), None).await;
    assert!(first.refresh_completions);
    assert!(!crate::directory::records::completed_removal(
        &hub.store.state(),
        &id
    ));
    let fresh = report(snapshot, Some(first.answered_in)).await;
    assert!(!fresh.refresh_completions);
    assert!(crate::directory::records::completed_removal(
        &hub.store.state(),
        &id
    ));
}

#[tokio::test]
async fn a_restore_claim_follows_a_reported_removal_before_its_notice_arrives() -> anyhow::Result<()>
{
    use shoal_protocol::hub::notices::{Notice, ThreadChange};
    let root = tempfile::tempdir()?;
    let hub = crate::stand_in::hub(&root, Default::default()).await;
    let own = hub.own_member().await?;
    let daemon = crate::stand_in::StandIn::default();
    let id = SpaceId::from("archive");
    let member = MemberId::from("desk");
    hub.store
        .write(|tx| {
            crate::test_support::record_machine(
                tx,
                "desk",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            )?;
            let fields = json!({"name": "archive", "status": "working", "parent": SpaceId::root()});
            crate::test_support::record_listed_space(tx, "desk", ("archive", 90), &fields)
        })
        .await?;
    let report = Report::Changes {
        changed: Vec::new(),
        removed: vec![id.clone()],
    };
    hub.record_report(&daemon, (&member, report, 12), Default::default(), None)
        .await?;
    let (_, floor) = hub.record_restore_claim(&own, &id).await?;
    assert_eq!(floor, 12);
    let removal = Notice::Threads {
        order: None,
        opener: id,
        change: ThreadChange::Removed { completion: None },
    };
    let reply = hub
        .submit_notice(&member, Some(member.clone()), 12, removal)
        .await?;
    assert!(matches!(reply, Reply::Delivered), "{reply:?}");
    assert_eq!(crate::test_support::held_calls(&hub.store.state()).len(), 1);
    Ok(())
}

#[tokio::test]
async fn an_invalid_report_cannot_exhaust_the_hubs_notice_sequence() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let hub = crate::stand_in::hub(&root, Default::default()).await;
    let own = hub.own_member().await?;
    let daemon = crate::stand_in::StandIn::default();
    let report = (&own, Report::Whole(Vec::new()), u64::MAX);
    let result = hub
        .record_report(&daemon, report, Default::default(), None)
        .await;
    assert!(result.is_err(), "{result:?}");
    assert_eq!(crate::notices::floor(&hub.store.state()), 0);
    Ok(())
}
