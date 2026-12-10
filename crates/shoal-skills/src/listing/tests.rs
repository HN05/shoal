use std::os::unix::fs::symlink;

use super::*;

fn tool(path: &Path) -> SkillDirectory {
    SkillDirectory {
        path: path.to_owned(),
        homes: Vec::new(),
    }
}

#[test]
fn each_entry_shows_its_origin_and_the_tools_that_hold_it() {
    let home = tempfile::tempdir().unwrap();
    let (agents, claude) = (home.path().join("agents"), home.path().join("claude"));
    for directory in [&agents, &claude] {
        fs::create_dir_all(directory.join("shoal")).unwrap();
    }
    fs::create_dir_all(agents.join("pdf")).unwrap();
    fs::create_dir_all(agents.join("old")).unwrap();
    fs::create_dir_all(claude.join("notes")).unwrap();
    let managed = Record {
        managed: ["shoal", "pdf", "old"].map(str::to_owned).into(),
        ..Record::default()
    };
    managed.save(&agents).unwrap();
    Record {
        managed: ["shoal".to_owned()].into(),
        ..Record::default()
    }
    .save(&claude)
    .unwrap();
    symlink(&agents, home.path().join("linked")).unwrap();
    let clash = SkillOrigin::Clash {
        sources: vec!["a".into(), "b".into()],
        built_in: false,
    };
    let selection = Selection {
        origins: BTreeMap::from([
            ("shoal".to_owned(), SkillOrigin::Shoal),
            (
                "pdf".to_owned(),
                SkillOrigin::Source {
                    source: "team".into(),
                },
            ),
        ]),
        clashes: BTreeMap::from([("xlsx".to_owned(), clash.clone())]),
        ..Selection::default()
    };
    let directories = BTreeMap::from([
        ("claude".to_owned(), tool(&claude)),
        ("codex".to_owned(), tool(&agents)),
        ("opencode".to_owned(), tool(&home.path().join("linked"))),
        ("grok".to_owned(), tool(&home.path().join("missing"))),
    ]);
    let listed = skill_rows(directories, &selection).unwrap();
    let rows: Vec<(&str, &SkillOrigin, Vec<&str>)> = (listed.iter())
        .map(|skill| {
            let tools = skill.tools.iter().map(String::as_str).collect();
            (skill.name.as_str(), &skill.origin, tools)
        })
        .collect();
    let team = SkillOrigin::Source {
        source: "team".into(),
    };
    assert_eq!(
        rows,
        [
            ("notes", &SkillOrigin::Local, vec!["claude"]),
            (
                "old",
                &SkillOrigin::KeptFromUnreadableSource,
                vec!["codex", "opencode"]
            ),
            ("pdf", &team, vec!["codex", "opencode"]),
            (
                "shoal",
                &SkillOrigin::Shoal,
                vec!["claude", "codex", "opencode"]
            ),
            ("xlsx", &clash, vec![]),
        ]
    );
}
