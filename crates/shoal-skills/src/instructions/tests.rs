use std::{fs, path::Path};

use shoal_protocol::agent::Agent;

use super::*;
use crate::tests::{Fixture, fixture};

fn instructions_source(name: &str, path: &Path) -> String {
    format!(
        "[machine.sources.{name}]\npath = '{}'\n[machine.sources.{name}.instructions]\n",
        path.display()
    )
}

fn rules(files: &[(&str, &str)]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, text) in files {
        fs::write(folder.path().join(name), text).unwrap();
    }
    folder
}

fn read(fixture: &Fixture, relative: &str) -> Option<String> {
    fs::read_to_string(fixture.home.path().join(relative)).ok()
}

#[tokio::test]
async fn each_tool_gets_all_md_and_its_nearest_file_with_includes_expanded() {
    let rules = rules(&[
        ("all.md", "Be brief.\n"),
        ("claude.md", "Claude rules.\n@style.md\n"),
        ("style.md", "Use short names.\n"),
        ("claude-direct.md", "Direct rules.\n"),
    ]);
    let home = tempfile::tempdir().unwrap();
    let direct = home.path().join(".claude-direct");
    fs::create_dir(&direct).unwrap();
    let profile = format!(
        "[agents.profiles.claude-direct]\nbase = 'claude'\nenv = {{ CLAUDE_CONFIG_DIR = '{}' }}\n",
        direct.display()
    );
    let text = instructions_source("personal", rules.path()) + &profile;
    let fixture = crate::tests::fixture_in(home, &text).await;
    fixture.skills.install_everywhere().await;
    let claude = read(&fixture, ".claude/CLAUDE.md").unwrap();
    assert!(
        claude.contains("Be brief.\n\nClaude rules.\nUse short names.\n"),
        "{claude}"
    );
    let direct = read(&fixture, ".claude-direct/CLAUDE.md").unwrap();
    assert!(direct.contains("Be brief.\n\nDirect rules.\n"), "{direct}");
    assert!(!direct.contains("Claude rules."), "{direct}");
    let codex = read(&fixture, ".codex/AGENTS.md").unwrap();
    assert!(
        codex.contains("Be brief.\n<!-- shoal:personal end"),
        "{codex}"
    );
}

#[tokio::test]
async fn a_launch_writes_only_its_tools_file_under_its_spaces_config_home() {
    let rules = rules(&[("all.md", "Be brief.\n")]);
    let fixture = fixture(&instructions_source("personal", rules.path())).await;
    let space = fixture.home.path().join("space-claude");
    fs::create_dir(&space).unwrap();
    let settings = (fixture.config.current())
        .resolve(&Default::default())
        .unwrap();
    let environment = BTreeMap::from([("CLAUDE_CONFIG_DIR".to_owned(), space.into())]);
    (fixture.skills)
        .install_for(&Agent::unchecked("claude".into()), &settings, &environment)
        .await;
    let written = read(&fixture, "space-claude/CLAUDE.md").unwrap();
    assert!(written.contains("Be brief."), "{written}");
    assert_eq!(read(&fixture, ".claude/CLAUDE.md"), None);
    assert_eq!(read(&fixture, ".codex/AGENTS.md"), None);
}

#[tokio::test]
async fn a_removed_source_takes_its_section_and_leaves_the_users_text() {
    let rules = rules(&[("all.md", "Be brief.\n")]);
    let fixture = fixture(&instructions_source("personal", rules.path())).await;
    fs::write(fixture.home.path().join(".claude/CLAUDE.md"), "# Mine\n").unwrap();
    fixture.skills.install_everywhere().await;
    let written = read(&fixture, ".claude/CLAUDE.md").unwrap();
    assert!(written.contains("shoal:personal"), "{written}");
    (fixture.config).publish(shoal_core::test_support::global_config(""));
    fixture.skills.install_everywhere().await;
    assert_eq!(read(&fixture, ".claude/CLAUDE.md").unwrap(), "# Mine\n");
}

#[tokio::test]
async fn an_include_cycle_alerts_once_across_passes() {
    let rules = rules(&[
        ("all.md", "@a.md\n"),
        ("a.md", "@b.md\n"),
        ("b.md", "@a.md\n"),
    ]);
    let fixture = fixture(&instructions_source("personal", rules.path())).await;
    fixture.skills.install_everywhere().await;
    fixture.skills.install_everywhere().await;
    let alerts = fixture.alerts().await;
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(alerts[0].contains("a.md → b.md → a.md"), "{alerts:?}");
}
