use super::*;

#[tokio::test]
async fn a_space_renames_itself_and_refuses_an_empty_change() {
    let fixture = Fixture::start().await;
    let mut agent = fixture
        .client(fixture.agent(&fixture.workspace).await)
        .await;

    let change = json!({"name": "renamed", "priority": 25});
    let set = agent.result("shoal/spaces/set", change).await;
    let empty = agent.call("shoal/spaces/set", json!({})).await;

    conforms(&set, "shoal/spaces/set");
    assert_eq!(set["name"], "renamed", "{set}");
    assert_eq!(set["previous_name"], "first", "{set}");
    assert_eq!(set["priority"], 25, "{set}");
    assert_eq!(
        error_code(&empty),
        (codes::SHOAL_FAILURE, Some("invalid_target"))
    );
}

#[tokio::test]
async fn the_user_moves_a_space_below_another_and_back_to_the_top() {
    let fixture = Fixture::start().await;
    let second = fixture.daemon.workspace("second").await;
    let other = SpaceSelector::Number(second.number).to_string();
    let mut user = fixture.client(fixture.user()).await;

    let below = json!({"space": other, "parent": fixture.space()});
    let moved = user.result("shoal/spaces/reparent", below).await;
    let top = json!({"space": other, "parent": "0"});
    let back = user.result("shoal/spaces/reparent", top).await;

    conforms(&moved, "shoal/spaces/reparent");
    assert_eq!(moved["changed"], true, "{moved}");
    assert_eq!(moved["to"]["name"], "first", "{moved}");
    conforms(&back, "shoal/spaces/reparent");
    assert_eq!(back["changed"], true, "{back}");
    assert_eq!(back["from"]["name"], "first", "{back}");
}
