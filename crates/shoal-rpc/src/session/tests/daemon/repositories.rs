use super::*;

#[tokio::test]
async fn a_renamed_repository_lists_by_its_new_name() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let path = fixture.daemon.repository.path.display().to_string();

    let rename = json!({"name": "renamed", "repository": path});
    let renamed = user.result("shoal/repositories/rename", rename).await;
    let listed = user.result("shoal/repositories/list", json!({})).await;

    conforms(&renamed, "shoal/repositories/rename");
    assert_eq!(renamed["name"], "renamed", "{renamed}");
    conforms(&listed, "shoal/repositories/list");
    let names: Vec<&Value> = (listed["entries"].as_array().unwrap().iter())
        .map(|entry| &entry["name"])
        .collect();
    assert!(names.contains(&&json!("renamed")), "{listed}");
}

#[tokio::test]
async fn a_repositorys_config_edit_reads_back_and_the_daemon_reloads() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;
    let path = fixture.daemon.repository.path.display().to_string();

    let before = (user.result("shoal/repositories/config", json!({"repository": path}))).await;
    let change = json!({"key": "pr.draft", "value": "true"});
    let edit = json!({"changes": [change], "repository": path});
    let edited = user.result("shoal/repositories/edit_config", edit).await;
    let after = (user.result("shoal/repositories/config", json!({"repository": path}))).await;
    let reloaded = user.result("shoal/config/reload", json!({})).await;

    assert_eq!(before["toml"], Value::Null, "{before}");
    conforms(&edited, "shoal/repositories/edit_config");
    conforms(&after, "shoal/repositories/config");
    assert_eq!(after["path"], edited["config"], "{after}");
    let toml = after["toml"].as_str().unwrap_or_default();
    assert!(toml.contains("draft = true"), "{after}");
    conforms(&reloaded, "shoal/config/reload");
}

#[tokio::test]
async fn failing_syncs_and_an_outside_worktrees_owner_read_back() {
    let fixture = Fixture::start().await;
    let checkout = fixture.daemon.repository.path.clone();
    let outside = checkout.with_file_name("outside");
    let outside_path = outside.display().to_string();
    git(
        &checkout,
        &["worktree", "add", "-q", "-b", "outside", &outside_path],
    );
    let mut user = fixture.client(fixture.user()).await;

    let failing = user
        .result("shoal/repositories/failing_syncs", json!({}))
        .await;
    let owner = json!({"path": outside_path});
    let owned = user
        .result("shoal/repositories/worktree_owner", owner)
        .await;

    conforms(&failing, "shoal/repositories/failing_syncs");
    assert_eq!(failing, json!([]));
    conforms(&owned, "shoal/repositories/worktree_owner");
    assert_eq!(
        owned["owner"],
        json!(fixture.daemon.repository.id),
        "{owned}"
    );
}
