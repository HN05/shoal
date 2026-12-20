use std::path::{Path, PathBuf};

use super::*;

fn settings(text: &str) -> Effective {
    let config = crate::config::Config::from_toml(text).unwrap();
    config.resolve(&Default::default()).unwrap()
}

fn files_of(text: &str) -> BTreeMap<String, InstructionsFile> {
    files(&settings(text), &BTreeMap::new(), Path::new("/home")).unwrap()
}

fn home(relative: &str) -> PathBuf {
    Path::new("/home").join(relative)
}

#[test]
fn built_in_tools_read_their_own_instruction_files() {
    let files = files_of("");
    assert_eq!(
        files["claude"],
        InstructionsFile {
            path: home(".claude/CLAUDE.md"),
            homes: vec![home(".claude")],
        }
    );
    assert_eq!(
        files["codex"],
        InstructionsFile {
            path: home(".codex/AGENTS.md"),
            homes: vec![home(".codex")],
        }
    );
    assert_eq!(files["opencode"].path, home(".config/opencode/AGENTS.md"));
    assert_eq!(files["pi"].path, home(".pi/agent/AGENTS.md"));
    assert!(!files.contains_key("grok"), "{files:?}");
}

#[test]
fn a_launch_profile_reads_the_file_in_its_own_config_directory() {
    let files = files_of(
        "[agents.profiles.claude-direct]\nbase = 'claude'\nenv = { CLAUDE_CONFIG_DIR = '~/.claude-direct' }\n",
    );
    assert_eq!(
        files["claude-direct"].path,
        home(".claude-direct/CLAUDE.md")
    );
}

#[test]
fn codex_reads_its_file_in_codex_home() {
    let environment = BTreeMap::from([("CODEX_HOME".to_owned(), "/srv/codex".into())]);
    let files = files(&settings(""), &environment, Path::new("/home")).unwrap();
    assert_eq!(files["codex"].path, Path::new("/srv/codex/AGENTS.md"));
}

#[test]
fn a_configured_file_replaces_the_default_and_needs_no_config_home() {
    let files = files_of(
        "[agents.profiles.grok]\ninstructions_file = '~/.grok/GROK.md'\n[agents.profiles.notes]\ninstructions_file = '/srv/notes/RULES.md'\n",
    );
    assert_eq!(
        files["grok"],
        InstructionsFile {
            path: home(".grok/GROK.md"),
            homes: Vec::new(),
        }
    );
    assert_eq!(files["notes"].path, Path::new("/srv/notes/RULES.md"));
}

#[test]
fn a_turned_off_tool_receives_no_instructions() {
    let files = files_of("[agents.profiles.codex]\nenabled = false\n");
    assert!(!files.contains_key("codex"), "{files:?}");
}

#[test]
fn a_profile_lineage_runs_through_its_bases() {
    let lineages = lineages(&settings(
        "[agents.profiles.claude-direct]\nbase = 'claude'\n[agents.profiles.claude-night]\nbase = 'claude-direct'\n",
    ));
    assert_eq!(
        lineages["claude-night"],
        ["claude-night", "claude-direct", "claude"]
    );
    assert_eq!(lineages["codex"], ["codex"]);
}
