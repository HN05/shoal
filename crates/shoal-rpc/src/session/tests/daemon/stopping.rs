use shoal_protocol::{
    demos::Launch,
    sessions::{HostName, Origin},
};

use super::*;

#[tokio::test]
async fn a_running_space_stops_once_the_user_confirms_its_command_ended() {
    let fixture = Fixture::start().await;
    fixture.daemon.run_demo(&fixture.workspace, demo()).await;
    let mut user = fixture.client(fixture.user()).await;
    let space = json!({"space": fixture.space()});

    let targets = user.result("shoal/spaces/stop_targets", json!({})).await;
    let checked = user.result("shoal/spaces/check_stop", space.clone()).await;
    let unproven = user.call("shoal/spaces/stop", space).await;
    let confirmed = json!({"space": fixture.space(), "acknowledge_unproven": true});
    let stopped = user.result("shoal/spaces/stop", confirmed).await;
    let after = user.result("shoal/spaces/stop_targets", json!({})).await;
    let missing = user
        .call("shoal/spaces/stop", json!({"space": "s999"}))
        .await;

    conforms(&targets, "shoal/spaces/stop_targets");
    assert_eq!(names(&targets), vec!["first"], "{targets}");
    assert_eq!(checked, Value::Null);
    assert_eq!(error_code(&unproven).1, Some("unproven_stop"), "{unproven}");
    conforms(&stopped, "shoal/spaces/stop");
    assert!(names(&after).is_empty(), "{after}");
    assert_eq!(error_code(&missing).1, Some("not_found"), "{missing}");
}

#[tokio::test]
async fn a_space_stops_its_leftovers_alone() {
    let fixture = Fixture::start().await;
    let mut agent = fixture
        .client(fixture.agent(&fixture.workspace).await)
        .await;

    let leftovers = json!({"selection": "leftovers"});
    let stopped = agent.result("shoal/spaces/stop_processes", leftovers).await;

    conforms(&stopped, "shoal/spaces/stop_processes");
    assert_eq!(stopped, json!({"space": "first", "processes": 0}));
}

fn demo() -> Launch {
    Launch {
        id: "tui".into(),
        name: "tui".into(),
        preset: None,
        open: None,
        scheme: None,
        viewer_command: None,
        environment: Default::default(),
        origin: Origin::created(HostName::Zmx, "tui".into()),
    }
}

fn names(spaces: &Value) -> Vec<&Value> {
    (spaces.as_array().unwrap().iter())
        .map(|space| &space["name"])
        .collect()
}
