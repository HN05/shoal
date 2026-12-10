use super::*;

fn changed(change: SkillChangeKind, commit: Option<&str>) -> SkillChanged {
    SkillChanged {
        source: "team".into(),
        name: "notes".into(),
        change,
        commit: commit.map(str::to_owned),
        adopted: Vec::new(),
    }
}

#[test]
fn a_pushed_change_names_its_short_commit() {
    let pushed = changed(SkillChangeKind::Added, Some("0123456789abcdef0123"));
    assert_eq!(
        message(&pushed),
        "Added skill notes to source team in commit 0123456789ab"
    );
}

#[test]
fn each_change_reads_as_what_it_did() {
    for (change, fragment) in [
        (SkillChangeKind::Updated, "Replaced"),
        (SkillChangeKind::Removed, "Removed"),
        (SkillChangeKind::Unchanged, "already"),
    ] {
        let text = message(&changed(change, None));
        assert!(text.contains(fragment), "{text}");
    }
}

#[test]
fn an_adopted_local_copy_is_named() {
    let adopting = SkillChanged {
        adopted: vec!["/home/me/.claude/skills".into()],
        ..changed(SkillChangeKind::Unchanged, None)
    };
    let text = message(&adopting);
    assert!(
        text.ends_with("manages the local copy in /home/me/.claude/skills"),
        "{text}"
    );
}
