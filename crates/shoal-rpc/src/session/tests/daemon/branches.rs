use super::*;

#[tokio::test]
async fn a_workspace_renames_its_branch_and_builds_on_another_until_cleared() {
    let fixture = Fixture::start().await;
    let second = fixture.daemon.workspace("second").await;
    let mut agent = fixture
        .client(fixture.agent(&fixture.workspace).await)
        .await;

    let renamed = agent
        .result("shoal/branches/rename", json!({"name": "renamed"}))
        .await;
    let base = SpaceSelector::Number(second.number).to_string();
    let set = agent
        .result("shoal/branches/set_base", json!({"base": base}))
        .await;
    let shown = agent.result("shoal/branches/base", json!({})).await;
    let cleared = agent.result("shoal/branches/clear_base", json!({})).await;

    conforms(&renamed, "shoal/branches/rename");
    assert_eq!(renamed["branch"], "renamed", "{renamed}");
    conforms(&set, "shoal/branches/set_base");
    let second_path = second.repository.worktree.path.display().to_string();
    assert_eq!(set["base_worktree"]["path"], json!(second_path), "{set}");
    assert_eq!(shown, set);
    conforms(&cleared, "shoal/branches/clear_base");
    assert_eq!(cleared["base_worktree"], Value::Null, "{cleared}");
}

#[tokio::test]
async fn a_new_branch_takes_a_name_or_the_pull_head_but_not_both() {
    let fixture = Fixture::start().await;
    let mut agent = fixture
        .client(fixture.agent(&fixture.workspace).await)
        .await;

    let both = json!({"name": "next", "pull_head": true});
    let refused = agent.call("shoal/branches/create", both).await;
    let named = agent
        .call("shoal/branches/create", json!({"name": "next"}))
        .await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
    let message = named["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("has the branch first"), "{named}");
}
