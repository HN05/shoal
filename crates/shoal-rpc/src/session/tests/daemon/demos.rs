use super::*;

#[tokio::test]
async fn a_workspace_without_demos_lists_none_and_a_bad_port_name_is_refused() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let space = json!({"space": fixture.space()});
    let running = user.result("shoal/demos/list", space.clone()).await;
    let configured = user.result("shoal/demos/configured", space).await;
    let start = json!({"command": ["true"], "ports": ["Web Port"], "space": fixture.space()});
    let refused = user.call("shoal/demos/start", start).await;

    conforms(&running, "shoal/demos/list");
    assert_eq!(running, json!([]), "{running}");
    conforms(&configured, "shoal/demos/configured");
    assert_eq!(configured, json!({}), "{configured}");
    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}
