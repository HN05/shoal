use super::*;

#[test]
fn scoped_runs_keep_their_token_to_fetch_secrets() {
    assert!(!must_authorize("tool", false, false).unwrap());
    assert!(must_authorize("tool", true, true).unwrap());
    assert!(must_authorize("tool", true, false).is_err());
}

#[test]
fn launchers_search_only_later_path_entries() {
    let path = OsStr::new("/inner:/outer:/bin");
    assert_eq!(
        path_after(path, Path::new("/inner")).unwrap(),
        "/outer:/bin"
    );
    assert_eq!(path_after(path, Path::new("/outer")).unwrap(), "/bin");
    assert_eq!(
        path_after(path, Path::new("/elsewhere")).unwrap(),
        "/inner:/outer:/bin"
    );
}

#[test]
fn a_tool_keeps_the_repository_its_caller_names() {
    let removed: Vec<_> = (tool_command(
        Path::new("git"),
        Vec::new(),
        Vec::new(),
        &Default::default(),
    )
    .get_envs())
    .filter(|(_, value)| value.is_none())
    .map(|(name, _)| name.to_string_lossy().into_owned())
    .collect();
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        assert!(
            !removed.iter().any(|removed| removed == name),
            "{removed:?}"
        );
    }
    assert!(
        removed
            .iter()
            .any(|removed| removed == crate::env::QUEUE_ENTRY),
        "{removed:?}"
    );
}
