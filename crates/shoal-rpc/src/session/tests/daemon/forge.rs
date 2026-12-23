use super::*;

#[tokio::test]
async fn a_forge_api_path_outside_the_api_is_refused() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let outside = json!({"path": "../user", "space": fixture.space()});
    let refused = user.call("shoal/forge/api", outside).await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}
