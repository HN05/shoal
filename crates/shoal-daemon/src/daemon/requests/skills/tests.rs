use std::fs;

use shoal_protocol::skills::{SkillChangeKind, SkillEdit};

use super::*;
use crate::daemon::{
    approvals::{Specification, Target, Undecided},
    test_support::{chat, configure, manager},
};

/// A daemon whose one skill source is a directory, and the change that
/// adds a Markdown file's skill.
async fn sourced() -> (tempfile::TempDir, Arc<Manager>, SkillChange) {
    let (temp, manager) = manager().await;
    let source = temp.path().join("skills");
    fs::create_dir(&source).unwrap();
    let config = format!(
        "[cleanup]\ngrace_minutes = 0\n[machine.sources.mine]\npath = '{}'\n[machine.sources.mine.skills]\n",
        source.display()
    );
    configure(&manager, &config).await;
    let file = temp.path().join("notes.md");
    fs::write(
        &file,
        "---\nname: notes\ndescription: Take notes\n---\nBody\n",
    )
    .unwrap();
    let add = SkillChange {
        source: None,
        replace: Default::default(),
        edit: SkillEdit::Add {
            path: file,
            name: None,
            description: None,
        },
    };
    (temp, manager, add)
}

#[tokio::test]
async fn an_agents_addition_waits_for_approval_that_shows_its_diff() {
    let (temp, manager, add) = sourced().await;
    let space = chat(&manager, "talk", "worker", None, None).await;
    let asked = change(&manager, &Caller::of_space(space.id), add).await;
    let Ok(Undecided(request)) = asked.unwrap_err().downcast::<Undecided>() else {
        panic!("expected an approval request");
    };
    assert_eq!(request.target, Target::Action(PermissionKey::Skills));
    let Specification::Action(bound) = &request.specification else {
        panic!("expected an action: {:?}", request.specification);
    };
    let diff = bound.detail.as_deref().unwrap_or_default();
    assert!(diff.contains("+Body"), "{diff}");
    assert!(!temp.path().join("skills/notes").exists());
}

#[tokio::test]
async fn the_users_addition_writes_at_once() {
    let (temp, manager, add) = sourced().await;
    let SkillChangeOutcome::Changed(changed) = change(&manager, Caller::root(), add).await.unwrap()
    else {
        panic!("asked the user");
    };
    assert_eq!(changed.change, SkillChangeKind::Added);
    assert!(temp.path().join("skills/notes/SKILL.md").is_file());
}
