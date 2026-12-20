use super::*;

#[test]
fn only_regular_markdown_files_with_tool_names_are_read() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    fs::write(path.join("all.md"), "Be brief.").unwrap();
    fs::write(path.join("claude-direct.md"), "Direct.").unwrap();
    fs::write(path.join("README.txt"), "Not instructions.").unwrap();
    fs::write(path.join(".hidden.md"), "Hidden.").unwrap();
    fs::write(path.join("two words.md"), "Bad name.").unwrap();
    fs::create_dir(path.join("folder.md")).unwrap();
    std::os::unix::fs::symlink(path.join("all.md"), path.join("codex.md")).unwrap();
    let files = files(path).unwrap();
    assert_eq!(
        files.keys().collect::<Vec<_>>(),
        ["all", "claude-direct"],
        "{files:?}"
    );
}
