use super::*;

#[tokio::test]
async fn a_workspace_returns_to_its_checkpoint_and_keeps_the_state_before() {
    let fixture = Fixture::start().await;
    let notes = fixture.workspace.repository.worktree.path.join("notes.md");
    std::fs::write(&notes, "kept\n").unwrap();
    let mut agent = fixture
        .client(fixture.agent(&fixture.workspace).await)
        .await;

    let taken = (agent.result("shoal/checkpoints/take", json!({"name": "kept"}))).await;
    std::fs::write(&notes, "changed\n").unwrap();
    let restore = json!({"checkpoint": taken["number"]});
    let restored = agent.result("shoal/checkpoints/restore", restore).await;
    let listed = agent.result("shoal/checkpoints/list", json!({})).await;
    let missing = json!({"workspace": "s999"});
    let refused = agent.call("shoal/checkpoints/list", missing).await;

    conforms(&taken, "shoal/checkpoints/take");
    assert_eq!(taken["name"], "kept", "{taken}");
    conforms(&restored, "shoal/checkpoints/restore");
    let returned_to = &restored["checkpoint"]["number"];
    assert_eq!(returned_to, &taken["number"], "{restored}");
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "kept\n");
    conforms(&listed, "shoal/checkpoints/list");
    let numbers: Vec<&Value> = (listed.as_array().unwrap().iter())
        .map(|checkpoint| &checkpoint["number"])
        .collect();
    assert_eq!(
        numbers,
        vec![&taken["number"], &restored["replaced"]["number"]],
        "{listed}"
    );
    assert_eq!(error_code(&refused).1, Some("not_found"), "{refused}");
}
