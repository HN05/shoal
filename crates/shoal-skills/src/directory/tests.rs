use std::os::unix::fs::symlink;

use super::*;

const BUILT_IN: &[Skill] = &[Skill {
    name: "shoal",
    contents: "this version",
}];

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn write_skill(entry: &Path, contents: &str) {
    fs::create_dir_all(entry).unwrap();
    fs::write(entry.join("SKILL.md"), contents).unwrap();
}

#[test]
fn a_skill_an_earlier_release_kept_is_replaced() {
    let directory = tempfile::tempdir().unwrap();
    write_skill(&directory.path().join("shoal"), "changed by hand");
    fs::write(
        directory.path().join(".shoal-skills.json"),
        r#"{"skills": {"shoal": "kept"}}"#,
    )
    .unwrap();
    assert!(install(directory.path(), BUILT_IN).unwrap().is_empty());
    assert_eq!(
        read(&directory.path().join("shoal/SKILL.md")),
        "this version"
    );
    let record = Record::load(directory.path()).unwrap().unwrap();
    assert_eq!(record.managed, ["shoal".to_owned()].into());
}

#[test]
fn a_managed_skill_becomes_a_regular_copy_and_leaves_a_linked_target_alone() {
    let directory = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    write_skill(elsewhere.path(), "the user's");
    symlink(elsewhere.path(), directory.path().join("shoal")).unwrap();
    Record {
        managed: ["shoal".to_owned()].into(),
        shadowed: Default::default(),
    }
    .save(directory.path())
    .unwrap();
    install(directory.path(), BUILT_IN).unwrap();
    let entry = directory.path().join("shoal");
    assert!(fs::symlink_metadata(&entry).unwrap().is_dir());
    assert!(
        fs::symlink_metadata(entry.join("SKILL.md"))
            .unwrap()
            .is_file()
    );
    assert_eq!(read(&entry.join("SKILL.md")), "this version");
    assert_eq!(read(&elsewhere.path().join("SKILL.md")), "the user's");
}

#[test]
fn local_skills_stay_untouched_and_a_shadowed_one_is_reported_once() {
    let directory = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    write_skill(&directory.path().join("shoal"), "the user's own");
    write_skill(&directory.path().join("notes"), "notes");
    write_skill(elsewhere.path(), "linked");
    symlink(elsewhere.path(), directory.path().join("linked")).unwrap();
    assert_eq!(install(directory.path(), BUILT_IN).unwrap(), ["shoal"]);
    assert!(install(directory.path(), BUILT_IN).unwrap().is_empty());
    assert_eq!(
        read(&directory.path().join("shoal/SKILL.md")),
        "the user's own"
    );
    assert_eq!(read(&directory.path().join("notes/SKILL.md")), "notes");
    let linked = directory.path().join("linked");
    assert!(fs::symlink_metadata(&linked).unwrap().is_symlink());
    assert_eq!(read(&linked.join("SKILL.md")), "linked");
}

#[test]
fn a_retired_skill_goes_and_leaves_the_files_beside_it() {
    let directory = tempfile::tempdir().unwrap();
    let (gone, kept) = (directory.path().join("gone"), directory.path().join("kept"));
    write_skill(&gone, "old");
    write_skill(&kept, "old");
    fs::write(kept.join("notes.txt"), "the user's").unwrap();
    Record {
        managed: ["gone".to_owned(), "kept".to_owned()].into(),
        shadowed: Default::default(),
    }
    .save(directory.path())
    .unwrap();
    install(directory.path(), BUILT_IN).unwrap();
    assert!(!gone.exists());
    assert!(!kept.join("SKILL.md").exists());
    assert_eq!(read(&kept.join("notes.txt")), "the user's");
    let record = Record::load(directory.path()).unwrap().unwrap();
    assert_eq!(record.managed, ["shoal".to_owned()].into());
}

#[test]
fn a_pass_cut_off_after_claiming_a_skill_finishes_it_next_time() {
    let directory = tempfile::tempdir().unwrap();
    // What a pass leaves when it stops after its claim, midway through
    // writing the skill.
    fs::create_dir(directory.path().join("shoal")).unwrap();
    let plan = decide::plan(&Record::default(), BUILT_IN, &BTreeMap::new());
    plan.claimed.save(directory.path()).unwrap();
    assert!(install(directory.path(), BUILT_IN).unwrap().is_empty());
    assert_eq!(
        read(&directory.path().join("shoal/SKILL.md")),
        "this version"
    );
}
