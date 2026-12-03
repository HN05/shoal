use serde_json::json;

use super::*;

fn summaries(spaces: &[(&str, &str)]) -> Sent {
    let summaries = (spaces.iter()).map(|(id, status)| {
        let summary: SpaceSummary = serde_json::from_value(json!({
            "id": id, "number": 1, "name": id, "kind": "chat", "status": status,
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
