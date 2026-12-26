use super::*;

#[tokio::test]
async fn the_user_lets_a_space_read_a_worktree_then_releases_it() {
    let fixture = Fixture::start().await;
    let second = fixture.daemon.workspace("second").await;
    let worktree = format!("w{}", second.repository.worktree.number);
    let space = fixture.space();
    let mut user = fixture.client(fixture.user()).await;

    let reading =
        json!({"worktree": worktree, "hold": true, "reason": "reviews it", "space": space});
    let read = user.result("shoal/worktrees/read", reading).await;
    let listed = user.result("shoal/worktrees/list", json!({})).await;
    let release = json!({"worktree": worktree, "space": space});
    let released = user.result("shoal/worktrees/release", release).await;
    let unheld = json!({"worktree": worktree, "hold": false, "reason": "reviews it"});
    let refused = user.call("shoal/worktrees/write", unheld).await;

    conforms(&read, "shoal/worktrees/read");
    assert_eq!(read["accessor"]["access"], "read", "{read}");
    assert_eq!(read["accessor"]["hold"]["reason"], "reviews it", "{read}");
    conforms(&listed, "shoal/worktrees/list");
    assert!(
        accessors_of(&listed, &second).contains(&&json!("first")),
        "{listed}"
    );
    conforms(&released, "shoal/worktrees/release");
    assert_eq!(
        error_code(&refused),
        (codes::SHOAL_FAILURE, Some("invalid_target"))
    );
}

#[tokio::test]
async fn a_worktree_goes_for_every_space_that_has_it() {
    let fixture = Fixture::start().await;
    let worktree = &fixture.workspace.repository.worktree;
    let mut user = fixture.client(fixture.user()).await;

    let selector = json!({"worktree": format!("w{}", worktree.number)});
    let goes = user.result("shoal/worktrees/remove", selector).await;
    let missing = json!({"worktree": "w999"});
    let refused = user.call("shoal/worktrees/remove", missing).await;

    conforms(&goes, "shoal/worktrees/remove");
    assert_eq!(goes, "now", "{goes}");
    assert!(!worktree.path.exists());
    assert_eq!(error_code(&refused).1, Some("not_found"), "{refused}");
}

/// The names of the spaces with access to the worktree of `workspace`.
fn accessors_of<'a>(listed: &'a Value, workspace: &Workspace) -> Vec<&'a Value> {
    let path = json!(workspace.repository.worktree.path.display().to_string());
    (listed.as_array().unwrap().iter())
        .filter(|listed| listed["worktree"]["path"] == path)
        .flat_map(|listed| listed["accessors"].as_array().unwrap())
        .map(|accessor| &accessor["name"])
        .collect()
}
