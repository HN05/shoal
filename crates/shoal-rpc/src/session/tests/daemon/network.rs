use super::*;

#[tokio::test]
async fn the_user_lists_the_gateways_devices_and_an_agent_cannot_pair_a_machine() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let mut agent = fixture
        .client(fixture.agent(&fixture.workspace).await)
        .await;

    let devices = user.result("shoal/network/devices", json!({})).await;
    let refused = agent.call("shoal/network/pair", json!({})).await;

    conforms(&devices, "shoal/network/devices");
    assert_eq!(devices, json!([]));
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("only the user's own terminal"),
        "{refused}"
    );
}
