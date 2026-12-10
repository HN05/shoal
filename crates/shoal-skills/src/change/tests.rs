use std::{fs, path::Path};

use shoal_core::test_support::{git, repository, set_config};
use shoal_protocol::skills::{
    Replacing, SkillChange, SkillChangeKind, SkillChangeOutcome, SkillEdit,
};

use super::*;
use crate::tests::{Fixture, directory_source, fixture, fixture_in, write_skill};

const NOTES: &str = "---\nname: notes\ndescription: Take notes\n---\nBody\n";

fn add(path: &Path) -> SkillChange {
    SkillChange {
        source: None,
        replace: Replacing::Ask,
        edit: SkillEdit::Add {
            path: path.to_owned(),
            name: None,
            description: None,
        },
    }
}

fn remove(name: &str) -> SkillChange {
    SkillChange {
        source: None,
        replace: Replacing::Ask,
        edit: SkillEdit::Remove { name: name.into() },
    }
}

/// Plan and apply `change`, which must need no answer.
async fn change(fixture: &Fixture, change: SkillChange) -> SkillChanged {
    match fixture.skills.plan_change(change).await.unwrap() {
        Planning::Write(planned) => fixture.skills.apply_change(*planned).await.unwrap(),
        Planning::Answer(SkillChangeOutcome::Changed(changed)) => changed,
        Planning::Answer(answer) => panic!("asked {answer:?}"),
    }
}

async fn answer(fixture: &Fixture, change: SkillChange) -> SkillChangeOutcome {
    match fixture.skills.plan_change(change).await.unwrap() {
        Planning::Answer(answer) => answer,
        Planning::Write(planned) => panic!("planned {}", planned.action()),
    }
}

/// A home with the directory sources `names` in it, which a test build
/// may write, and the config that names them.
fn home_with_sources(names: &[&str]) -> (tempfile::TempDir, String) {
    let home = tempfile::tempdir().unwrap();
    let mut config = String::new();
    for name in names {
        let source = home.path().join(name);
        fs::create_dir(&source).unwrap();
        config.push_str(&directory_source(name, &source));
    }
    (home, config)
}

async fn sourced(names: &[&str]) -> (Fixture, Vec<std::path::PathBuf>) {
    let (home, config) = home_with_sources(names);
    let sources = names.iter().map(|name| home.path().join(name)).collect();
    (fixture_in(home, &config).await, sources)
}

fn installed(fixture: &Fixture, name: &str) -> Option<String> {
    let file = fixture
        .home
        .path()
        .join(".claude/skills")
        .join(name)
        .join("SKILL.md");
    fs::read_to_string(file).ok()
}

#[tokio::test]
async fn an_added_file_lands_in_the_source_and_installs_at_once() {
    let (fixture, sources) = sourced(&["mine"]).await;
    let source = &sources[0];
    let file = fixture.home.path().join("review-checklist.md");
    fs::write(&file, "Check every PR\n").unwrap();
    let mut adding = add(&file);
    if let SkillEdit::Add { description, .. } = &mut adding.edit {
        *description = Some("Check a PR".into());
    }
    let changed = change(&fixture, adding).await;
    assert_eq!(
        (changed.name.as_str(), changed.change),
        ("review-checklist", SkillChangeKind::Added)
    );
    let written = fs::read_to_string(source.join("review-checklist/SKILL.md")).unwrap();
    assert!(written.contains("description: \"Check a PR\""), "{written}");
    assert_eq!(
        installed(&fixture, "review-checklist").as_deref(),
        Some(written.as_str())
    );
}

#[tokio::test]
async fn a_replacement_waits_for_its_diff_to_be_accepted() {
    let (fixture, sources) = sourced(&["mine"]).await;
    let source = &sources[0];
    write_skill(&source.join("notes"), NOTES);
    let file = fixture.home.path().join("notes.md");
    fs::write(&file, NOTES.replace("Body", "New body")).unwrap();
    let SkillChangeOutcome::ConfirmReplace { diff, .. } = answer(&fixture, add(&file)).await else {
        panic!("replaced without asking");
    };
    assert!(diff.contains("-Body\n+New body\n"), "{diff}");
    let changed = change(
        &fixture,
        SkillChange {
            replace: Replacing::Any,
            ..add(&file)
        },
    )
    .await;
    assert_eq!(changed.change, SkillChangeKind::Updated);
    let written = fs::read_to_string(source.join("notes/SKILL.md")).unwrap();
    assert!(written.contains("New body"), "{written}");
}

#[tokio::test]
async fn the_same_files_change_nothing() {
    let (fixture, sources) = sourced(&["mine"]).await;
    let source = &sources[0];
    write_skill(&source.join("notes"), NOTES);
    let file = fixture.home.path().join("notes.md");
    fs::write(&file, NOTES).unwrap();
    let changed = change(&fixture, add(&file)).await;
    assert_eq!(changed.change, SkillChangeKind::Unchanged);
}

#[tokio::test]
async fn several_sources_ask_unless_one_is_the_default() {
    let (fixture, _) = sourced(&["first", "second"]).await;
    let file = fixture.home.path().join("notes.md");
    fs::write(&file, NOTES).unwrap();
    assert_eq!(
        answer(&fixture, add(&file)).await,
        SkillChangeOutcome::ChooseSource {
            sources: vec!["first".into(), "second".into()]
        }
    );
    let (home, config) = home_with_sources(&["first", "second"]);
    let configured = format!("{config}[machine.skills]\ndefault_source = 'second'\n");
    let fixture = fixture_in(home, &configured).await;
    let file = fixture.home.path().join("notes.md");
    fs::write(&file, NOTES).unwrap();
    assert_eq!(change(&fixture, add(&file)).await.source, "second");
}

#[tokio::test]
async fn a_removed_skill_leaves_the_source_and_every_tool() {
    let (fixture, sources) = sourced(&["mine"]).await;
    let source = &sources[0];
    write_skill(&source.join("notes"), NOTES);
    fixture.skills.install_everywhere().await;
    assert!(installed(&fixture, "notes").is_some());
    let changed = change(&fixture, remove("notes")).await;
    assert_eq!(changed.change, SkillChangeKind::Removed);
    assert!(!source.join("notes").exists());
    assert_eq!(installed(&fixture, "notes"), None);
    let refusal = fixture
        .skills
        .plan_change(remove("notes"))
        .await
        .err()
        .unwrap();
    assert!(
        format!("{refusal:#}").contains("supply the skill notes"),
        "{refusal:#}"
    );
}

#[tokio::test]
async fn a_local_skill_added_becomes_the_managed_copy() {
    let (fixture, sources) = sourced(&["mine"]).await;
    let source = &sources[0];
    let local = fixture.home.path().join(".claude/skills/notes");
    write_skill(&local, NOTES);
    let changed = change(&fixture, add(&local)).await;
    assert!(source.join("notes/SKILL.md").is_file());
    let skills = fs::canonicalize(fixture.home.path().join(".claude/skills")).unwrap();
    assert_eq!(changed.adopted, std::slice::from_ref(&skills));
    let record = Record::load(&skills).unwrap().unwrap();
    assert!(record.managed.contains("notes"), "{record:?}");
    fixture.skills.install_everywhere().await;
    assert_eq!(fixture.alerts().await, Vec::<String>::new());
}

#[tokio::test]
async fn the_action_binds_the_files_it_writes() {
    let (fixture, _) = sourced(&["mine"]).await;
    let file = fixture.home.path().join("notes.md");
    let mut actions = Vec::new();
    for body in ["One", "Two"] {
        fs::write(&file, NOTES.replace("Body", body)).unwrap();
        let Planning::Write(planned) = fixture.skills.plan_change(add(&file)).await.unwrap() else {
            panic!("asked before an addition");
        };
        assert!(planned.diff().contains(body), "{}", planned.diff());
        actions.push(planned.action());
    }
    assert!(
        actions[0].starts_with("add skill notes to source mine (sha256 "),
        "{actions:?}"
    );
    assert_ne!(actions[0], actions[1]);
}

/// A bare remote of skills, with the global config of a source that
/// clones it.
fn git_source(root: &Path) -> (std::path::PathBuf, String) {
    let work = repository(root, "work");
    let remote = root.join("skills.git");
    git(
        root,
        &[
            "clone",
            "-q",
            "--bare",
            work.to_str().unwrap(),
            remote.to_str().unwrap(),
        ],
    );
    let config = format!(
        "[machine.sources.team]\nurl = '{}'\n[machine.sources.team.skills]\n",
        remote.display()
    );
    (remote, config)
}

/// Clone the Git source and let its clone commit as the test's identity,
/// which a user's own Git config gives the daemon.
async fn cloned(fixture: &Fixture) {
    fixture.skills.fetch_sources(true).await;
    set_config(
        &fixture.state.path().join("sources/team"),
        &[
            ("user.name", "Shoal Test"),
            ("user.email", "shoal@example.invalid"),
        ],
    );
}

#[tokio::test]
async fn a_git_source_takes_a_commit_per_change() {
    let root = tempfile::tempdir().unwrap();
    let (remote, config) = git_source(root.path());
    let fixture = fixture(&config).await;
    cloned(&fixture).await;
    let file = fixture.home.path().join("notes.md");
    fs::write(&file, NOTES).unwrap();
    let added = change(&fixture, add(&file)).await;
    let log = |remote: &Path| git(remote, &["log", "--format=%s", "-1"]);
    assert_eq!(log(&remote).trim(), "Add skill notes");
    assert_eq!(
        added.commit.as_deref(),
        Some(git(&remote, &["rev-parse", "HEAD"]).trim())
    );
    assert_eq!(installed(&fixture, "notes").as_deref(), Some(NOTES));

    let removed = change(&fixture, remove("notes")).await;
    assert_eq!(removed.change, SkillChangeKind::Removed);
    assert_eq!(log(&remote).trim(), "Remove skill notes");
    assert_eq!(installed(&fixture, "notes"), None);
}

fn subject(files: Option<&str>) -> Subject {
    let file = |contents: &str| File {
        contents: contents.as_bytes().to_vec(),
        executable: false,
    };
    Subject {
        name: "notes".into(),
        files: files.map(|contents| Files::from([("SKILL.md".to_owned(), file(contents))])),
        read: None,
        candidates: Vec::new(),
        what: String::new(),
    }
}

#[test]
fn a_change_is_what_it_does_to_the_source() {
    let held = subject(Some("held")).files.unwrap();
    for (adding, held, kind) in [
        (Some("held"), Some(&held), SkillChangeKind::Unchanged),
        (Some("new"), Some(&held), SkillChangeKind::Updated),
        (Some("new"), None, SkillChangeKind::Added),
        (None, Some(&held), SkillChangeKind::Removed),
    ] {
        assert_eq!(change_kind("mine", &subject(adding), held).unwrap(), kind);
    }
    let refusal = change_kind("mine", &subject(None), None).unwrap_err();
    assert!(format!("{refusal}").contains("no skill notes"), "{refusal}");
}

#[tokio::test]
async fn a_name_another_source_supplies_is_refused_unless_its_list_leaves_it_out() {
    let (home, config) = home_with_sources(&["first", "second"]);
    write_skill(&home.path().join("second/notes"), NOTES);
    let fixture = fixture_in(home, &config).await;
    let file = fixture.home.path().join("notes.md");
    fs::write(&file, NOTES.replace("Body", "Mine")).unwrap();
    let to_first = SkillChange {
        source: Some("first".into()),
        ..add(&file)
    };
    let refusal = fixture.skills.plan_change(to_first).await.err().unwrap();
    assert!(
        format!("{refusal:#}").contains("source second supplies"),
        "{refusal:#}"
    );

    let (home, config) = home_with_sources(&["first", "second"]);
    write_skill(&home.path().join("second/notes"), NOTES);
    let narrowed = config.replace(
        "[machine.sources.second.skills]\n",
        "[machine.sources.second.skills]\nskills = ['other']\n",
    );
    let fixture = fixture_in(home, &narrowed).await;
    let file = fixture.home.path().join("notes.md");
    fs::write(&file, NOTES).unwrap();
    let to_first = SkillChange {
        source: Some("first".into()),
        ..add(&file)
    };
    assert_eq!(change(&fixture, to_first).await.source, "first");
}

#[tokio::test]
async fn a_local_copy_of_what_the_source_holds_is_adopted() {
    let (fixture, sources) = sourced(&["mine"]).await;
    write_skill(&sources[0].join("notes"), NOTES);
    let local = fixture.home.path().join(".claude/skills/notes");
    write_skill(&local, NOTES);
    let changed = change(&fixture, add(&local)).await;
    assert_eq!(changed.change, SkillChangeKind::Unchanged);
    let skills = fs::canonicalize(fixture.home.path().join(".claude/skills")).unwrap();
    assert_eq!(changed.adopted, std::slice::from_ref(&skills));
    let record = Record::load(&skills).unwrap().unwrap();
    assert!(record.managed.contains("notes"), "{record:?}");
}

#[tokio::test]
async fn a_source_changed_since_the_plan_refuses_the_change() {
    let (fixture, sources) = sourced(&["mine"]).await;
    let file = fixture.home.path().join("notes.md");
    fs::write(&file, NOTES).unwrap();
    let Planning::Write(planned) = fixture.skills.plan_change(add(&file)).await.unwrap() else {
        panic!("asked before an addition");
    };
    write_skill(&sources[0].join("notes"), &NOTES.replace("Body", "Theirs"));
    let refusal = fixture.skills.apply_change(*planned).await.unwrap_err();
    assert!(
        format!("{refusal:#}").contains("since this change was planned"),
        "{refusal:#}"
    );
    let held = fs::read_to_string(sources[0].join("notes/SKILL.md")).unwrap();
    assert!(held.contains("Theirs"), "{held}");
}

#[test]
fn a_skills_list_refuses_an_addition_it_leaves_out_but_not_a_removal() {
    let source = EnabledSource {
        name: "mine".into(),
        location: Location::Directory("/skills".into()),
        skills: Some(shoal_core::config::sources::SkillsKind {
            path: std::path::PathBuf::new(),
            only: Some(["other".to_owned()].into()),
        }),
    };
    let refusal = ensure_listed(&source, &subject(Some("new"))).unwrap_err();
    assert!(
        format!("{refusal}").contains("leaves out notes"),
        "{refusal}"
    );
    assert!(ensure_listed(&source, &subject(None)).is_ok());
}

#[tokio::test]
async fn a_replacement_or_removal_leaves_files_no_diff_showed() {
    let (fixture, sources) = sourced(&["mine"]).await;
    let folder = sources[0].join("notes");
    write_skill(&folder, NOTES);
    fs::write(folder.join(".data"), "unseen").unwrap();
    let file = fixture.home.path().join("notes.md");
    fs::write(&file, NOTES.replace("Body", "New")).unwrap();
    change(
        &fixture,
        SkillChange {
            replace: Replacing::Any,
            ..add(&file)
        },
    )
    .await;
    assert_eq!(fs::read_to_string(folder.join(".data")).unwrap(), "unseen");
    change(&fixture, remove("notes")).await;
    assert!(!folder.join("SKILL.md").exists());
    assert_eq!(fs::read_to_string(folder.join(".data")).unwrap(), "unseen");
}

#[test]
fn a_replacement_takes_only_the_diff_it_was_given() {
    assert!(!replaces(&Replacing::Ask, "d1"));
    assert!(replaces(&Replacing::Any, "d1"));
    let accepted = Replacing::Accepted { diff: "d1".into() };
    assert!(replaces(&accepted, "d1"));
    assert!(!replaces(&accepted, "d2"));
}

#[tokio::test]
async fn a_diff_accepted_before_the_source_changed_is_asked_again() {
    let (fixture, sources) = sourced(&["mine"]).await;
    write_skill(&sources[0].join("notes"), NOTES);
    let file = fixture.home.path().join("notes.md");
    fs::write(&file, NOTES.replace("Body", "Mine")).unwrap();
    let SkillChangeOutcome::ConfirmReplace { accept, .. } = answer(&fixture, add(&file)).await
    else {
        panic!("replaced without asking");
    };
    write_skill(&sources[0].join("notes"), &NOTES.replace("Body", "Theirs"));
    let accepted = SkillChange {
        replace: Replacing::Accepted {
            diff: accept.clone(),
        },
        ..add(&file)
    };
    let SkillChangeOutcome::ConfirmReplace {
        diff,
        accept: again,
        ..
    } = answer(&fixture, accepted).await
    else {
        panic!("replaced a diff nobody accepted");
    };
    assert_ne!(again, accept);
    assert!(diff.contains("-Theirs"), "{diff}");
}

#[tokio::test]
async fn of_two_plans_for_one_name_in_two_sources_the_second_is_refused() {
    let (fixture, _) = sourced(&["first", "second"]).await;
    let file = fixture.home.path().join("notes.md");
    fs::write(&file, NOTES).unwrap();
    let mut plans = Vec::new();
    for source in ["first", "second"] {
        let to = SkillChange {
            source: Some(source.into()),
            ..add(&file)
        };
        let Planning::Write(planned) = fixture.skills.plan_change(to).await.unwrap() else {
            panic!("asked before an addition");
        };
        plans.push(*planned);
    }
    let second = plans.pop().unwrap();
    fixture
        .skills
        .apply_change(plans.pop().unwrap())
        .await
        .unwrap();
    let refusal = fixture.skills.apply_change(second).await.unwrap_err();
    assert!(
        format!("{refusal:#}").contains("source first supplies"),
        "{refusal:#}"
    );
}

#[tokio::test]
async fn a_local_skill_edited_after_the_plan_stays_local() {
    let (fixture, _) = sourced(&["mine"]).await;
    let local = fixture.home.path().join(".claude/skills/notes");
    write_skill(&local, NOTES);
    let Planning::Write(planned) = fixture.skills.plan_change(add(&local)).await.unwrap() else {
        panic!("asked before an addition");
    };
    write_skill(&local, &NOTES.replace("Body", "Edited since"));
    let changed = fixture.skills.apply_change(*planned).await.unwrap();
    assert_eq!(changed.adopted, Vec::<std::path::PathBuf>::new());
    let kept = fs::read_to_string(local.join("SKILL.md")).unwrap();
    assert!(kept.contains("Edited since"), "{kept}");
}

#[tokio::test]
async fn a_skill_another_machine_pushed_since_the_last_fetch_is_removed() {
    let root = tempfile::tempdir().unwrap();
    let (remote, config) = git_source(root.path());
    let fixture = fixture(&config).await;
    cloned(&fixture).await;
    let other = root.path().join("other");
    git(
        root.path(),
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    write_skill(&other.join("notes"), NOTES);
    shoal_core::test_support::git_with_identity(&other, &["add", "notes"]);
    shoal_core::test_support::git_with_identity(&other, &["commit", "-q", "-m", "notes"]);
    git(&other, &["push", "-q", "origin", "HEAD"]);
    let removed = change(&fixture, remove("notes")).await;
    assert_eq!(removed.change, SkillChangeKind::Removed);
}

#[tokio::test]
async fn a_named_source_removes_while_another_cannot_be_fetched() {
    let (home, config) = home_with_sources(&["local"]);
    write_skill(&home.path().join("local/notes"), NOTES);
    let unreachable = format!(
        "{config}[machine.sources.team]\nurl = '{}'\n[machine.sources.team.skills]\n",
        home.path().join("missing").display()
    );
    let fixture = fixture_in(home, &unreachable).await;
    let from_local = SkillChange {
        source: Some("local".into()),
        ..remove("notes")
    };
    assert_eq!(
        change(&fixture, from_local).await.change,
        SkillChangeKind::Removed
    );
}
