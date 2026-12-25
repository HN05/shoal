use super::*;

#[tokio::test]
async fn a_new_workspace_diffs_from_its_base_and_merges_cleanly() {
    let fixture = Fixture::start().await;
    let mut agent = fixture
        .client(fixture.agent(&fixture.workspace).await)
        .await;

    let base = agent.result("shoal/diffs/base", json!({})).await;
    let check = agent.result("shoal/diffs/conflicts", json!({})).await;

    conforms(&base, "shoal/diffs/base");
    let worktree = &fixture.workspace.repository.worktree;
    assert_eq!(base["path"], json!(worktree.path), "{base}");
    assert_eq!(base["workspace_id"], json!(fixture.workspace.id), "{base}");
    conforms(&check, "shoal/diffs/conflicts");
    assert_eq!(check["conflicts"], false, "{check}");
    assert_eq!(check["files"], json!([]), "{check}");
}
