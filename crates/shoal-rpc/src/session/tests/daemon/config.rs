use super::*;

/// The layer `report` takes `key` from.
fn layer<'a>(report: &'a Value, key: &str) -> &'a Value {
    let entries = report["entries"].as_array().unwrap();
    let entry = entries.iter().find(|entry| entry["key"] == key);
    &entry.unwrap_or_else(|| panic!("no {key}: {report}"))["layer"]
}

#[tokio::test]
async fn config_shows_the_checkout_it_runs_in_else_the_global_layers() {
    let fixture = Fixture::start().await;
    let checkout = fixture.daemon.repository.path.clone();
    let path = checkout.display().to_string();
    let mut user = fixture.client(fixture.user()).await;
    let change = json!({"key": "pr.draft", "value": "true"});
    let edit = json!({"changes": [change], "repository": path});
    user.result("shoal/repositories/edit_config", edit).await;
    let mut in_checkout = Client::connect_in(fixture.user(), Some(checkout));
    in_checkout.initialize().await;

    let here = in_checkout.result("shoal/config/show", json!({})).await;
    let named = (user.result("shoal/config/show", json!({"repository": path}))).await;
    let nowhere = user.result("shoal/config/show", json!({})).await;
    let global = (user.result("shoal/config/show", json!({"global": true}))).await;
    let both = json!({"repository": path, "global": true});
    let refused = user.call("shoal/config/show", both).await;

    conforms(&here, "shoal/config/show");
    assert_eq!(layer(&here, "pr.draft"), "local_config", "{here}");
    assert_eq!(named, here);
    assert_ne!(layer(&nowhere, "pr.draft"), "local_config", "{nowhere}");
    assert_eq!(nowhere, global);
    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target"))
    );
}

#[tokio::test]
async fn config_shows_the_workspace_it_runs_in() {
    let fixture = Fixture::start().await;
    let worktree = &fixture.workspace.repository.worktree.path;
    std::fs::write(worktree.join(".shoal.toml"), "[pr]\ndraft = true\n").unwrap();
    let mut agent = fixture
        .client(fixture.agent(&fixture.workspace).await)
        .await;
    let mut user = fixture.client(fixture.user()).await;

    let here = agent.result("shoal/config/show", json!({})).await;
    let named = (user.result("shoal/config/show", json!({"workspace": fixture.space()}))).await;

    conforms(&here, "shoal/config/show");
    assert_eq!(layer(&here, "pr.draft"), "worktree_file", "{here}");
    assert_eq!(named, here);
}
