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

#[tokio::test]
async fn a_repositorys_commands_read_by_layer_and_by_name() {
    let fixture = Fixture::start().await;
    let checkout = fixture.daemon.repository.path.clone();
    let path = checkout.display().to_string();
    let mut user = fixture.client(fixture.user()).await;
    let command = r#"{ cmd = ["echo", "hello"] }"#;
    let change = json!({"key": "commands.hello", "value": command});
    let edit = json!({"changes": [change], "repository": path});
    user.result("shoal/repositories/edit_config", edit).await;

    let listed = (user.result("shoal/config/commands", json!({"repository": path}))).await;
    let named = json!({"name": "hello", "repository": path});
    let hello = user.result("shoal/config/command", named).await;
    let unknown = json!({"name": "hello", "global": true});
    let elsewhere = user.result("shoal/config/command", unknown).await;
    let files = (user.result("shoal/config/files", json!({"repository": path}))).await;
    let installed = user
        .result("shoal/config/installed_agents", json!({}))
        .await;

    conforms(&listed, "shoal/config/commands");
    let hello_listed = (listed.as_array().unwrap().iter()).find(|entry| entry["name"] == "hello");
    let hello_listed = hello_listed.unwrap_or_else(|| panic!("no hello: {listed}"));
    assert_eq!(hello_listed["layer"], "local_config", "{listed}");
    conforms(&hello, "shoal/config/command");
    assert_eq!(
        hello,
        json!({"named": "command", "argv": ["echo", "hello"]})
    );
    assert_eq!(elsewhere, json!({"named": "unknown"}));
    conforms(&files, "shoal/config/files");
    assert_eq!(files["worktree"], json!(path), "{files}");
    conforms(&installed, "shoal/config/installed_agents");
}

#[tokio::test]
async fn an_agent_reads_its_own_spaces_agent_abilities_and_permissions() {
    let fixture = Fixture::start().await;
    let mut agent = fixture
        .client(fixture.agent(&fixture.workspace).await)
        .await;
    let mut user = fixture.client(fixture.user()).await;

    let abilities = json!({"agent": "claude"});
    let own = agent
        .result("shoal/config/agent_abilities", abilities)
        .await;
    let named = json!({"agent": "claude", "space": fixture.space()});
    let users = user.result("shoal/config/agent_abilities", named).await;
    let held = agent.result("shoal/permissions/held", json!({})).await;
    let missing = json!({"repository": "r999"});
    let refused = agent.call("shoal/permissions/held", missing).await;

    conforms(&own, "shoal/config/agent_abilities");
    assert_eq!(own, users);
    conforms(&held, "shoal/permissions/held");
    assert!(
        held.as_object().is_some_and(|keys| !keys.is_empty()),
        "{held}"
    );
    assert_eq!(error_code(&refused).1, Some("not_found"), "{refused}");
}
