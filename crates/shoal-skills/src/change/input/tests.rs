use std::os::unix::fs::PermissionsExt as _;

use super::*;

const DESCRIBED: &str = "---\nname: review\ndescription: Check a PR\n---\nBody\n";

#[test]
fn the_frontmatter_names_the_skill_and_stays_as_written() {
    let (name, text) = named("file", DESCRIBED, None, None).unwrap();
    assert_eq!((name.as_str(), text.as_str()), ("review", DESCRIBED));
}

#[test]
fn a_file_without_a_name_takes_its_own_and_gets_it_written() {
    let (name, text) = named("notes", "Body\n", None, Some("Notes")).unwrap();
    assert_eq!(name, "notes");
    assert_eq!(
        frontmatter::fields(&text),
        Fields {
            name: Some("notes".into()),
            description: Some("Notes".into())
        }
    );
    let (name, _) = named("notes", "Body\n", Some("renamed"), Some("Notes")).unwrap();
    assert_eq!(name, "renamed");
}

#[test]
fn a_missing_description_or_a_conflict_is_refused() {
    let cases = [
        named("notes", "Body\n", None, None),
        named("file", DESCRIBED, Some("other"), None),
        named("file", DESCRIBED, None, Some("Another")),
        named("shoal", "Body\n", None, Some("Mine")),
        named("bad name", "Body\n", None, Some("Mine")),
    ];
    for case in cases {
        assert!(case.is_err(), "accepted {case:?}");
    }
}

#[test]
fn a_folder_brings_its_files_and_a_file_becomes_skill_md() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("ios-release");
    fs::create_dir_all(folder.join("scripts")).unwrap();
    fs::write(folder.join(SKILL_FILE), "Body\n").unwrap();
    let script = folder.join("scripts/ship.sh");
    fs::write(&script, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let (skill, _) = read(&folder, None, Some("Ship")).unwrap();
    assert_eq!(skill.name, "ios-release");
    assert!(skill.files["scripts/ship.sh"].executable);

    let file = root.path().join("review-checklist.md");
    fs::write(&file, "Body\n").unwrap();
    let (skill, read) = read(&file, None, Some("Check")).unwrap();
    assert_eq!(read[SKILL_FILE].contents, b"Body\n");
    assert_eq!(skill.name, "review-checklist");
    assert_eq!(skill.files.keys().collect::<Vec<_>>(), [SKILL_FILE]);
}

#[test]
fn a_folder_without_skill_md_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let refusal = format!("{:#}", read(root.path(), None, Some("x")).unwrap_err());
    assert!(refusal.contains(SKILL_FILE), "{refusal}");
}
