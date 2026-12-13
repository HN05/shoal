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

#[test]
fn a_file_can_replace_a_folder_when_the_diff_drops_every_file() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path();
    let held = files(&[
        ("SKILL.md", "old"),
        ("scripts/run.sh", "echo"),
        ("scripts/lib/helper", "help"),
    ]);
    change_folder(folder, None, Some(&held)).unwrap();
    let new = files(&[("SKILL.md", "new"), ("scripts", "run")]);
    change_folder(folder, Some(&held), Some(&new)).unwrap();
    assert_eq!(fs::read_to_string(folder.join("scripts")).unwrap(), "run");
    assert_eq!(fs::read_to_string(folder.join("SKILL.md")).unwrap(), "new");
}

#[test]
fn a_nested_dotfile_blocks_folder_replacement_before_any_write() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path();
    let held = files(&[("SKILL.md", "old"), ("scripts/lib/helper", "help")]);
    change_folder(folder, None, Some(&held)).unwrap();
    let hidden = folder.join("scripts/lib/.local");
    fs::write(&hidden, "private").unwrap();
    let new = files(&[("SKILL.md", "new"), ("scripts", "run")]);
    let refusal = change_folder(folder, Some(&held), Some(&new)).unwrap_err();
    assert!(format!("{refusal:#}").contains(".local"), "{refusal:#}");
    assert_eq!(fs::read_to_string(hidden).unwrap(), "private");
    assert_eq!(
        fs::read_to_string(folder.join("scripts/lib/helper")).unwrap(),
        "help"
    );
    assert_eq!(fs::read_to_string(folder.join("SKILL.md")).unwrap(), "old");
}

#[test]
fn a_link_inside_a_folder_blocks_replacement() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path();
    let held = files(&[("SKILL.md", "old"), ("scripts/run.sh", "echo")]);
    change_folder(folder, None, Some(&held)).unwrap();
    let link = folder.join("scripts/link");
    std::os::unix::fs::symlink("missing", &link).unwrap();
    let new = files(&[("SKILL.md", "new"), ("scripts", "run")]);
    let refusal = change_folder(folder, Some(&held), Some(&new)).unwrap_err();
    assert!(
        format!("{refusal:#}").contains("scripts/link"),
        "{refusal:#}"
    );
    assert!(link.is_symlink(), "{}", link.display());
    assert_eq!(fs::read_to_string(folder.join("SKILL.md")).unwrap(), "old");
}
