use super::*;

const HOURLY: &str = "[triggers.check]\non = 'timer'\nevery = '1h'\nmode = 'chat'\n\
                      agent = 'claude'\ntask = 'Check the queue'\n";

#[tokio::test]
async fn a_paused_trigger_lists_as_paused_until_it_resumes() {
    let fixture = Fixture::start().await;
    configure(&fixture.daemon.manager, HOURLY).await;
    let mut user = fixture.client(fixture.user()).await;

    let paused = user
        .result("shoal/triggers/pause", json!({"name": "check"}))
        .await;
    let listed = user.result("shoal/triggers/list", json!({})).await;
    let resumed = user
        .result("shoal/triggers/resume", json!({"name": "check"}))
        .await;

    conforms(&paused, "shoal/triggers/pause");
    assert_eq!(paused["paused"], true, "{paused}");
    conforms(&listed, "shoal/triggers/list");
    let check = (listed.as_array().unwrap().iter()).find(|trigger| trigger["name"] == "check");
    assert_eq!(
        check.map(|check| &check["paused"]),
        Some(&json!(true)),
        "{listed}"
    );
    conforms(&resumed, "shoal/triggers/resume");
    assert_eq!(resumed["paused"], false, "{resumed}");
}

#[tokio::test]
async fn triggers_of_no_registered_repository_or_of_two_places_are_refused() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let elsewhere = json!({"repository": "https://example.com/other/repo"});
    let refused = user.call("shoal/triggers/list", elsewhere).await;
    let both = json!({"space": fixture.space(), "repository": "r1"});
    let ambiguous = user.call("shoal/triggers/list", both).await;

    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("shoal repo add"), "{refused}");
    assert_eq!(
        error_code(&ambiguous),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{ambiguous}"
    );
}
