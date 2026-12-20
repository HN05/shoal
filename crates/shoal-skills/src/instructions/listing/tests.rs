use std::fs;

use shoal_core::config::sources::{InstructionsKind, Location};

use super::*;

#[test]
fn a_source_lists_the_tools_whose_files_hold_its_section_and_its_unused_files() {
    let home = tempfile::tempdir().unwrap();
    let rules = home.path().join("rules");
    fs::create_dir(&rules).unwrap();
    fs::write(rules.join("all.md"), "Be brief.").unwrap();
    fs::write(rules.join("cluade.md"), "Misnamed.").unwrap();
    let source = EnabledSource {
        name: "personal".into(),
        location: Location::Directory(rules.clone()),
        skills: None,
        instructions: Some(InstructionsKind {
            path: std::path::PathBuf::new(),
        }),
    };
    let (claude, codex) = (home.path().join("CLAUDE.md"), home.path().join("AGENTS.md"));
    let written = section::section("personal", &rules.display().to_string(), "Be brief.");
    fs::write(&claude, format!("{written}\nMine\n")).unwrap();
    fs::write(&codex, "Mine\n").unwrap();
    let file = |path: &std::path::Path| InstructionsFile {
        path: path.to_owned(),
        homes: Vec::new(),
    };
    let files = BTreeMap::from([
        ("claude".to_owned(), file(&claude)),
        ("codex".to_owned(), file(&codex)),
    ]);
    let lineages = ["claude", "codex"]
        .map(|tool| (tool.to_owned(), vec![tool.to_owned()]))
        .into();
    let statuses = statuses(
        files,
        &[source],
        &Clones::new(home.path().join("clones")),
        &lineages,
    );
    assert_eq!(
        statuses["personal"],
        InstructionsStatus {
            tools: vec!["claude".into()],
            unused: vec!["cluade".into()],
        }
    );
}
