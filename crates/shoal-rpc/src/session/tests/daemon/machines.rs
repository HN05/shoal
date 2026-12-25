use super::*;

#[tokio::test]
async fn unpausing_a_machine_that_is_not_paused_says_so() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let unpaused = user.result("shoal/machines/unpause", json!({})).await;
    let paused = user.result("shoal/machines/pause", json!({})).await;

    conforms(&unpaused, "shoal/machines/unpause");
    assert_eq!(unpaused["paused_since"], Value::Null, "{unpaused}");
    conforms(&paused, "shoal/machines/pause");
}

#[tokio::test]
async fn caffeine_holds_its_level_over_the_config_until_it_ends() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let until = shoal_protocol::time::UnixTime::now().seconds() + 3600;

    let caffeinate = json!({"level": "always", "until": until});
    let caffeine = user.result("shoal/machines/caffeinate", caffeinate).await;
    let this = json!({"machine": "m."});
    let state = (user.result("shoal/machines/keep_awake_level", this)).await;

    conforms(&caffeine, "shoal/machines/caffeinate");
    assert_eq!(caffeine["level"], "always", "{caffeine}");
    conforms(&state, "shoal/machines/keep_awake_level");
    assert_eq!(state["caffeine"], caffeine, "{state}");
}
