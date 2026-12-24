use super::*;

#[tokio::test]
async fn an_issue_is_refused_where_a_revert_takes_a_pr() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let issue = json!({"pr": "i7", "space": fixture.space()});
    let refused = user.call("shoal/prs/revert", issue).await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}
