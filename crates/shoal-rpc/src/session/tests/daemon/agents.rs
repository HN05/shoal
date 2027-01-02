use super::*;

#[tokio::test]
async fn a_space_without_an_agent_has_none_to_restart_or_resume() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let space = json!({"space": fixture.space()});

    let running = user.result("shoal/agents/running", space.clone()).await;
    let restart = user.result("shoal/agents/restart", space.clone()).await;
    let options = json!({
        "space": fixture.space(), "now": true, "fresh": true, "prompt": "Check disk usage",
    });
    let fresh = user.result("shoal/agents/restart", options).await;
    let cancelled = (user.result("shoal/agents/cancel_restart", space.clone())).await;
    let resumed = user.result("shoal/agents/resume", space.clone()).await;
    let session = user.call("shoal/agents/session", space).await;
    let missing = json!({"space": "s999"});
    let refused = user.call("shoal/agents/restart", missing).await;

    conforms(&running, "shoal/agents/running");
    assert_eq!(running, json!([]));
    conforms(&restart, "shoal/agents/restart");
    assert_eq!(restart["outcome"], "absent", "{restart}");
    conforms(&fresh, "shoal/agents/restart");
    conforms(&cancelled, "shoal/agents/cancel_restart");
    conforms(&resumed, "shoal/agents/resume");
    assert_eq!(resumed["outcome"], "nothing", "{resumed}");
    assert_eq!(error_code(&session).1, Some("not_found"), "{session}");
    assert_eq!(error_code(&refused).1, Some("not_found"), "{refused}");
}
