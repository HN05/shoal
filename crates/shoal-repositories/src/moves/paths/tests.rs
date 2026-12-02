use super::*;

fn registered(path: &str, source: &str) -> Repository {
    let mut repository = shoal_protocol::test_support::repository("repo", Path::new(path));
    repository.source = source.into();
    repository.workspaces_dir = PathBuf::from(path).join("workspaces");
    repository
}

#[test]
fn a_moved_repository_s_paths_and_local_source_point_at_the_destination() {
    let moved = moved(
        registered("/old/app", "/old/app"),
        "/old".as_ref(),
        "/new".as_ref(),
    );
    assert_eq!(
        (moved.path, moved.workspaces_dir, moved.source),
        (
            "/new/app".into(),
            "/new/app/workspaces".into(),
            "/new/app".to_owned()
        )
    );
}

#[test]
fn a_url_source_and_paths_outside_the_directory_stay() {
    let url = "https://forge.example/team/app";
    let moved = moved(
        registered("/older/app", url),
        "/old".as_ref(),
        "/new".as_ref(),
    );
    assert_eq!(
        (moved.path, moved.source),
        ("/older/app".into(), url.to_owned())
    );
}
