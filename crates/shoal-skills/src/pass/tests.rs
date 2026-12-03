use std::{os::unix::fs::symlink, path::Path};

use shoal_core::skills::BUILT_IN;

use super::*;

fn built_in() -> Vec<Skill> {
    BUILT_IN.iter().map(Skill::built_in).collect()
}

fn tool(path: &Path, homes: &[&Path]) -> SkillDirectory {
    SkillDirectory {
        path: path.to_owned(),
        homes: homes.iter().map(|home| home.to_path_buf()).collect(),
    }
}

fn holds_shoal_skill(directory: &Path) -> bool {
    let file = directory.join("shoal/SKILL.md");
    fs::read_to_string(&file).ok().as_deref() == Some(BUILT_IN[0].contents)
}

#[test]
fn a_tool_receives_skills_only_where_its_config_home_exists() {
    let home = tempfile::tempdir().unwrap();
    let (claude, codex) = (home.path().join(".claude"), home.path().join(".codex"));
    fs::create_dir(&claude).unwrap();
    let directories = BTreeMap::from([
        (
            "claude".to_owned(),
            tool(&claude.join("skills"), &[&claude]),
        ),
        (
            "codex".to_owned(),
            tool(&home.path().join(".agents/skills"), &[&codex]),
        ),
    ]);
    assert!(install(directories, &built_in(), true, &Reach::Anywhere).is_empty());
    assert!(holds_shoal_skill(&claude.join("skills")));
    assert!(!home.path().join(".agents").exists());
}

#[test]
fn a_configured_directory_is_created() {
    let home = tempfile::tempdir().unwrap();
    let configured = home.path().join("factory/skills");
    let directories = BTreeMap::from([("droid".to_owned(), tool(&configured, &[]))]);
    install(directories, &built_in(), true, &Reach::Anywhere);
    assert!(holds_shoal_skill(&configured));
}

#[test]
fn directories_linked_together_receive_one_copy() {
    let home = tempfile::tempdir().unwrap();
    let (claude, agents) = (home.path().join(".claude"), home.path().join(".agents"));
    fs::create_dir_all(agents.join("skills")).unwrap();
    fs::create_dir(&claude).unwrap();
    symlink(agents.join("skills"), claude.join("skills")).unwrap();
    // A local skill named like Shoal's in the shared directory is reported
    // once, not once per tool.
    fs::create_dir(agents.join("skills/shoal")).unwrap();
    let directories = BTreeMap::from([
        (
            "claude".to_owned(),
            tool(&claude.join("skills"), &[&claude]),
        ),
        ("codex".to_owned(), tool(&agents.join("skills"), &[&agents])),
    ]);
    let shadowed = install(directories, &built_in(), true, &Reach::Anywhere);
    assert_eq!(
        shadowed,
        [Shadowed {
            skill: "shoal".into(),
            directory: fs::canonicalize(agents.join("skills")).unwrap(),
        }]
    );
    assert!(
        fs::symlink_metadata(claude.join("skills"))
            .unwrap()
            .is_symlink()
    );
}

#[test]
fn a_directory_out_of_reach_is_left_alone_even_through_a_link() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let claude = home.path().join(".claude");
    symlink(elsewhere.path(), &claude).unwrap();
    let reach = Reach::Below(fs::canonicalize(home.path()).unwrap());
    let outside = elsewhere.path().join("configured");
    let directories = BTreeMap::from([
        (
            "claude".to_owned(),
            tool(&claude.join("skills"), &[&claude]),
        ),
        ("droid".to_owned(), tool(&outside, &[])),
        ("own".to_owned(), tool(&home.path().join("own"), &[])),
    ]);
    install(directories, &built_in(), true, &reach);
    assert!(!elsewhere.path().join("skills").exists());
    assert!(!outside.exists());
    assert!(holds_shoal_skill(&home.path().join("own")));
}
