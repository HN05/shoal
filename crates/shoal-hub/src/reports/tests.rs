use serde_json::json;

use super::*;

fn summaries(spaces: &[(&str, &str)]) -> Sent {
    let summaries = (spaces.iter()).map(|(id, status)| {
        let summary: SpaceSummary = serde_json::from_value(json!({
            "id": id,
            "number": 1,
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
    hub.reported.0.send_replace(HashSet::from([id.clone()]));
    assert!(hub.listed(&id).await);
}

/// A repository registered here asks the machine to measure its capacity
/// again, since the capacity lists what each registration launches.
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
    let mut reported = hub.reported.0.subscribe();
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

/// What `wait` returns. Should `reporting` end first, as a failed report
/// ends it, fail with its error instead of waiting out [`HANG`].
///
/// [`HANG`]: crate::stand_in::HANG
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
