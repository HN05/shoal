use super::*;

#[test]
fn session_files_go_under_the_target_over_older_copies() {
    let root = tempfile::tempdir().unwrap();
    let (source, target) = (root.path().join("work"), root.path().join("personal"));
    let relative = PathBuf::from("projects/repo/session.jsonl");
    std::fs::create_dir_all(source.join("projects/repo")).unwrap();
    std::fs::write(source.join(&relative), "new").unwrap();
    std::fs::create_dir_all(target.join("projects/repo")).unwrap();
    std::fs::write(target.join(&relative), "old").unwrap();
    let files = [(source.join(&relative), relative.clone())];
    copy_session_files(files.into_iter(), &target).unwrap();
    assert_eq!(
        std::fs::read_to_string(target.join(&relative)).unwrap(),
        "new"
    );
}

#[test]
fn a_shared_session_directory_keeps_its_files() {
    let root = tempfile::tempdir().unwrap();
    let relative = PathBuf::from("projects/repo/session.jsonl");
    std::fs::create_dir_all(root.path().join("projects/repo")).unwrap();
    std::fs::write(root.path().join(&relative), "kept").unwrap();
    let files = [(root.path().join(&relative), relative.clone())];
    copy_session_files(files.into_iter(), root.path()).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.path().join(&relative)).unwrap(),
        "kept"
    );
}
