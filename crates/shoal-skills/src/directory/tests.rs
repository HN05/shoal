use std::{
    os::unix::fs::{PermissionsExt, symlink},
    sync::LazyLock,
};

use super::*;

static BUILT_IN: LazyLock<Vec<Skill>> = LazyLock::new(|| {
    vec![Skill::built_in(&shoal_core::skills::Skill {
        name: "shoal",
        contents: "this version",
    })]
});

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn write_skill(entry: &Path, contents: &str) {
    fs::create_dir_all(entry).unwrap();
    fs::write(entry.join("SKILL.md"), contents).unwrap();
}

#[test]
fn an_old_record_stops_installation_without_changing_the_directory() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(".shoal-skills.json");
    let record = r#"{"skills": {"shoal": "kept"}}"#;
    fs::write(&path, record).unwrap();
    write_skill(&directory.path().join("shoal"), "changed by hand");

    let error = install(directory.path(), &BUILT_IN, true)
        .unwrap_err()
        .to_string();
    assert!(error.contains(&path.display().to_string()), "{error}");
    assert!(error.contains("remove it to start over"), "{error}");
    assert_eq!(read(&path), record);
    assert_eq!(
        read(&directory.path().join("shoal/SKILL.md")),
        "changed by hand"
    );
}

#[test]
fn a_managed_skill_becomes_a_regular_copy_and_leaves_a_linked_target_alone() {
    let directory = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    write_skill(elsewhere.path(), "the user's");
    symlink(elsewhere.path(), directory.path().join("shoal")).unwrap();
    Record {
        managed: ["shoal".to_owned()].into(),
        ..Record::default()
    }
    .save(directory.path())
    .unwrap();
    install(directory.path(), &BUILT_IN, true).unwrap();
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
    assert_eq!(
        install(directory.path(), &BUILT_IN, true).unwrap(),
        ["shoal"]
    );
    assert!(
        install(directory.path(), &BUILT_IN, true)
            .unwrap()
            .is_empty()
    );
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
        ..Record::default()
    }
    .save(directory.path())
    .unwrap();
    install(directory.path(), &BUILT_IN, true).unwrap();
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
    let plan = decide::plan(&Record::default(), &BUILT_IN, &BTreeMap::new(), true);
    plan.claimed.save(directory.path()).unwrap();
    assert!(
        install(directory.path(), &BUILT_IN, true)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        read(&directory.path().join("shoal/SKILL.md")),
        "this version"
    );
}

fn tool_skill(version: &str, files: &[(&str, bool)]) -> Skill {
    let files = files.iter().map(|(path, executable)| {
        let file = File {
            contents: format!("{path} {version}").into_bytes(),
            executable: *executable,
        };
        ((*path).to_owned(), file)
    });
    Skill {
        name: "pdf".into(),
        files: files.collect(),
    }
}

#[test]
fn a_skill_folder_is_copied_whole_and_drops_what_its_source_dropped() {
    let directory = tempfile::tempdir().unwrap();
    let entry = directory.path().join("pdf");
    let first = [tool_skill(
        "1",
        &[
            ("SKILL.md", false),
            ("scripts/fill.py", true),
            ("old/notes.md", false),
        ],
    )];
    install(directory.path(), &first, true).unwrap();
    assert_eq!(read(&entry.join("scripts/fill.py")), "scripts/fill.py 1");
    let mode = fs::metadata(entry.join("scripts/fill.py"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o111, 0o111, "{mode:o}");
    fs::write(entry.join("scripts/cache.json"), "the user's").unwrap();

    let second = [tool_skill(
        "2",
        &[("SKILL.md", false), ("scripts/fill.py", true)],
    )];
    install(directory.path(), &second, true).unwrap();
    assert_eq!(read(&entry.join("SKILL.md")), "SKILL.md 2");
    assert!(!entry.join("old").exists());
    assert_eq!(read(&entry.join("scripts/cache.json")), "the user's");

    install(directory.path(), &[], true).unwrap();
    assert!(!entry.join("SKILL.md").exists());
    assert!(!entry.join("scripts/fill.py").exists());
    assert_eq!(read(&entry.join("scripts/cache.json")), "the user's");
}

#[test]
fn a_changed_mode_or_file_is_written_again() {
    let directory = tempfile::tempdir().unwrap();
    let skill = [tool_skill("1", &[("SKILL.md", false), ("run.sh", true)])];
    install(directory.path(), &skill, true).unwrap();
    let script = directory.path().join("pdf/run.sh");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o644)).unwrap();
    let record = Record::load(directory.path()).unwrap().unwrap();
    let found = observe(directory.path(), &record, &skill).unwrap();
    assert_eq!(found["pdf"], Found::Other);
    install(directory.path(), &skill, true).unwrap();
    let found = observe(directory.path(), &record, &skill).unwrap();
    assert_eq!(found["pdf"], Found::Current);
}

#[test]
fn a_file_below_a_linked_folder_stays_where_the_link_leads() {
    // Once as a file the skill drops, once as the skill goes.
    let dropped = [tool_skill("2", &[("SKILL.md", false)])];
    for next in [&dropped[..], &[]] {
        let directory = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        fs::write(elsewhere.path().join("run.sh"), "the user's").unwrap();
        let skill = [tool_skill(
            "1",
            &[("SKILL.md", false), ("scripts/run.sh", true)],
        )];
        install(directory.path(), &skill, true).unwrap();
        let scripts = directory.path().join("pdf/scripts");
        fs::remove_dir_all(&scripts).unwrap();
        symlink(elsewhere.path(), &scripts).unwrap();
        install(directory.path(), next, true).unwrap();
        assert_eq!(read(&elsewhere.path().join("run.sh")), "the user's");
    }
}

#[test]
fn a_folder_the_skill_turned_into_a_file_is_replaced() {
    let directory = tempfile::tempdir().unwrap();
    let folder = [tool_skill(
        "1",
        &[("SKILL.md", false), ("scripts/run.sh", true)],
    )];
    install(directory.path(), &folder, true).unwrap();
    let file = [tool_skill("2", &[("SKILL.md", false), ("scripts", false)])];
    install(directory.path(), &file, true).unwrap();
    assert_eq!(read(&directory.path().join("pdf/scripts")), "scripts 2");
}

#[test]
fn a_linked_folder_with_the_same_files_becomes_a_copy() {
    let directory = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let skill = [tool_skill(
        "1",
        &[("SKILL.md", false), ("scripts/run.sh", true)],
    )];
    install(directory.path(), &skill, true).unwrap();
    let scripts = directory.path().join("pdf/scripts");
    fs::rename(&scripts, elsewhere.path().join("scripts")).unwrap();
    symlink(elsewhere.path().join("scripts"), &scripts).unwrap();
    let record = Record::load(directory.path()).unwrap().unwrap();
    let found = observe(directory.path(), &record, &skill).unwrap();
    assert_eq!(found["pdf"], Found::Other);
    install(directory.path(), &skill, true).unwrap();
    assert!(fs::symlink_metadata(&scripts).unwrap().is_dir());
    assert_eq!(read(&scripts.join("run.sh")), "scripts/run.sh 1");
}
