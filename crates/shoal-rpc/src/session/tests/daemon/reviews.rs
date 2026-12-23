use super::*;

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
