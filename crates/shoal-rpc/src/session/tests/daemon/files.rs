use super::*;

#[tokio::test]
async fn a_file_added_from_the_clients_directory_copies_into_another_once() {
    let fixture = Fixture::start().await;
    let worktree = fixture.workspace.repository.worktree.path.clone();
    std::fs::write(worktree.join("report.md"), "All green\n").unwrap();
    let mut user = Client::connect_in(fixture.user(), Some(worktree));
    user.initialize().await;
    let out = tempfile::tempdir().unwrap();

    let add = json!({"files": [{"path": "report.md"}], "space": fixture.space()});
    let added = user.result("shoal/files/add", add).await;
    let copy = json!({"space": fixture.space(), "directory": out.path()});
    let copied = user.result("shoal/files/copy", copy.clone()).await;
    let again = user.call("shoal/files/copy", copy).await;

    conforms(&added, "shoal/files/add");
    conforms(&copied, "shoal/files/copy");
    let copy = out.path().join("report.md");
    assert_eq!(copied, json!([copy]));
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "All green\n");
    let message = again["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("`overwrite`"), "{again}");
}

#[tokio::test]
async fn deleting_every_spaces_files_with_a_space_named_is_refused() {
    let fixture = Fixture::start().await;
    let mut user = fixture.client(fixture.user()).await;

    let every = json!({"every": true, "space": fixture.space()});
    let refused = user.call("shoal/files/remove", every).await;

    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target")),
        "{refused}"
    );
}
