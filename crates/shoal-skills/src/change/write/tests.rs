use super::*;

fn file(contents: &str) -> File {
    File {
        contents: contents.as_bytes().to_vec(),
        executable: false,
    }
}

fn files(entries: &[(&str, &str)]) -> Files {
    (entries.iter())
        .map(|(path, contents)| ((*path).to_owned(), file(contents)))
        .collect()
}

#[test]
fn a_link_where_a_new_file_goes_refuses_before_anything_changes() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("notes");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("SKILL.md"), "old").unwrap();
    std::os::unix::fs::symlink(root.path(), folder.join("scripts")).unwrap();
    let held = files(&[("SKILL.md", "old")]);
    let new = files(&[("SKILL.md", "new"), ("scripts/run.sh", "echo")]);
    let refusal = change_folder(&folder, Some(&held), Some(&new)).unwrap_err();
    assert!(format!("{refusal:#}").contains("scripts"), "{refusal:#}");
    assert_eq!(fs::read_to_string(folder.join("SKILL.md")).unwrap(), "old");
}

#[test]
fn a_folder_without_a_skill_shoal_read_is_left_alone() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("notes");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("README.md"), "theirs").unwrap();
    let new = files(&[("SKILL.md", "new"), ("README.md", "mine")]);
    let refusal = change_folder(&folder, None, Some(&new)).unwrap_err();
    assert!(
        format!("{refusal:#}").contains("no SKILL.md"),
        "{refusal:#}"
    );
    assert_eq!(
        fs::read_to_string(folder.join("README.md")).unwrap(),
        "theirs"
    );
}

#[test]
fn a_shown_file_may_become_a_folder() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("notes");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("SKILL.md"), "old").unwrap();
    fs::write(folder.join("scripts"), "a file").unwrap();
    let held = files(&[("SKILL.md", "old"), ("scripts", "a file")]);
    let new = files(&[("SKILL.md", "new"), ("scripts/run.sh", "echo")]);
    change_folder(&folder, Some(&held), Some(&new)).unwrap();
    assert_eq!(
        fs::read_to_string(folder.join("scripts/run.sh")).unwrap(),
        "echo"
    );
}
