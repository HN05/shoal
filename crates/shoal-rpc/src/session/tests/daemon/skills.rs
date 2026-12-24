use super::*;

#[tokio::test]
async fn the_machines_skills_list_and_a_relative_skill_needs_the_clients_directory() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let listed = user.result("shoal/skills/list", json!({})).await;
    let relative = user
        .call("shoal/skills/add", json!({"path": "notes/SKILL.md"}))
        .await;

    conforms(&listed, "shoal/skills/list");
    assert_eq!(
        error_code(&relative),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{relative}"
    );
}
