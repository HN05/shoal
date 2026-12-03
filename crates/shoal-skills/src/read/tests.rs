use std::{collections::BTreeSet, os::unix::fs::symlink, path::PathBuf};

use super::*;

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn kind(path: &str, only: Option<&[&str]>) -> SkillsKind {
    SkillsKind {
        path: PathBuf::from(path),
        only: only.map(|names| names.iter().map(|name| (*name).to_owned()).collect()),
    }
}

fn names(skills: &[Skill]) -> Vec<&str> {
    skills.iter().map(|skill| skill.name.as_str()).collect()
}

#[test]
fn each_folder_with_a_skill_file_is_a_skill() {
    let root = tempfile::tempdir().unwrap();
    let skills = root.path().join("skills");
    write(&skills.join("pdf/SKILL.md"), "pdf");
    write(&skills.join("pdf/scripts/fill.py"), "fill");
    write(&skills.join("pdf/.cache"), "left out");
    write(&skills.join("pdf/a\\b.txt"), "no path the record takes");
    write(
        &skills.join("pdf/c\\d/e.txt"),
        "below no folder the record takes",
    );
    write(&skills.join("notes/README.md"), "no skill file");
    write(&skills.join("bad name/SKILL.md"), "invalid name");
    write(&skills.join(".hidden/SKILL.md"), "hidden");
    let elsewhere = tempfile::tempdir().unwrap();
    write(&elsewhere.path().join("SKILL.md"), "linked");
    symlink(elsewhere.path(), skills.join("linked")).unwrap();
    symlink(
        elsewhere.path().join("SKILL.md"),
        skills.join("pdf/link.md"),
    )
    .unwrap();

    let read = super::skills(root.path(), &kind("skills", None)).unwrap();
    assert_eq!(names(&read), ["pdf"]);
    let paths: BTreeSet<&str> = read[0].files.keys().map(String::as_str).collect();
    assert_eq!(paths, BTreeSet::from(["SKILL.md", "scripts/fill.py"]));
}

#[test]
fn a_skills_list_takes_only_the_skills_it_names() {
    let root = tempfile::tempdir().unwrap();
    for name in ["pdf", "xlsx", "docx"] {
        write(&root.path().join(name).join("SKILL.md"), name);
    }
    let read = super::skills(root.path(), &kind("", Some(&["pdf", "xlsx"]))).unwrap();
    assert_eq!(names(&read), ["pdf", "xlsx"]);
}

#[test]
fn a_missing_folder_is_an_error() {
    let root = tempfile::tempdir().unwrap();
    assert!(super::skills(root.path(), &kind("skills", None)).is_err());
}
