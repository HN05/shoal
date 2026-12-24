use super::*;

#[tokio::test]
async fn the_users_approval_submits_a_review_that_lists_and_shows_by_selector() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let approve = json!({"space": fixture.space(), "approve": true, "summary": "Ship it."});
    let submitted = user.result("shoal/reviews/submit", approve).await;
    let listed = user
        .result("shoal/reviews/list", json!({"space": fixture.space()}))
        .await;
    let number = submitted["number"].as_u64().unwrap_or_default();
    let selector = format!("{}/review{number}", fixture.space());
    let shown = user
        .result("shoal/reviews/show", json!({"review": selector}))
        .await;

    conforms(&submitted, "shoal/reviews/submit");
    conforms(&listed, "shoal/reviews/list");
    assert_eq!(listed[0]["number"], submitted["number"], "{listed}");
    conforms(&shown, "shoal/reviews/show");
    assert_eq!(shown["id"], submitted["id"], "{shown}");
}

#[tokio::test]
async fn a_cancel_outside_every_space_without_a_pending_review_is_refused() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let refused = user.call("shoal/reviews/cancel", json!({})).await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}

#[tokio::test]
async fn a_thread_is_refused_where_a_review_belongs() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let thread = format!("{}/t1", fixture.space());
    let refused = user
        .call("shoal/reviews/show", json!({"review": thread}))
        .await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}

#[tokio::test]
async fn a_pr_of_no_registered_repository_is_refused_for_review() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let elsewhere = json!({"pr": "https://example.com/other/repo/pulls/3"});
    let refused = user.call("shoal/reviews/request", elsewhere).await;
    let both = json!({"pr": "pr3", "space": fixture.space()});
    let ambiguous = user.call("shoal/reviews/request", both).await;

    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("shoal repo add"), "{refused}");
    assert_eq!(
        error_code(&ambiguous),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{ambiguous}"
    );
}
