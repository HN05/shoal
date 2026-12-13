use std::path::{Path, PathBuf};

use super::*;

fn directories_of(text: &str) -> BTreeMap<String, SkillDirectory> {
    let config = crate::config::Config::from_toml(text).unwrap();
    let settings = config.resolve(&Default::default()).unwrap();
    directories(&settings, &BTreeMap::new(), Path::new("/home")).unwrap()
}

fn home(relative: &str) -> PathBuf {
    Path::new("/home").join(relative)
}

#[test]
fn built_in_tools_receive_skills_once_their_config_home_exists() {
    let directories = directories_of("");
    let agents = SkillDirectory {
        path: home(".agents/skills"),
        homes: vec![home(".codex"), home(".agents")],
    };
    for name in ["codex", "opencode", "pi"] {
        assert_eq!(directories[name], agents, "{name}");
    }
    assert_eq!(
        directories["claude"],
        SkillDirectory {
            path: home(".claude/skills"),
            homes: vec![home(".claude")],
        }
    );
    assert_eq!(directories["grok"].homes, [home(".grok")]);
}

#[test]
fn a_launch_profile_receives_skills_in_its_own_config_directory() {
    let directories = directories_of(
        "[agents.profiles.claude-work]\nbase = 'claude'\nenv = { CLAUDE_CONFIG_DIR = '~/.claude-work' }\n",
    );
    assert_eq!(
        directories["claude-work"],
        SkillDirectory {
            path: home(".claude-work/skills"),
            homes: vec![home(".claude-work")],
        }
    );
}

#[test]
fn a_configured_skill_directory_needs_no_config_home() {
    let directories = directories_of(
        "[agents.profiles.droid]\ncommand = ['droid']\nskill_dir = '~/.factory/skills'\n\
         [agents.profiles.notes]\nskill_dir = '/notes'\n",
    );
    assert_eq!(
        directories["droid"],
        SkillDirectory {
            path: home(".factory/skills"),
            homes: Vec::new(),
        }
    );
    assert_eq!(directories["notes"].path, Path::new("/notes"));
}

#[test]
fn tools_without_a_skill_directory_or_turned_off_receive_none() {
    let directories = directories_of(
        "[agents.profiles.droid]\ncommand = ['droid']\n\
         [agents.profiles.claude]\nenabled = false\n\
         [agents.profiles.happy]\nenabled = true\n",
    );
    assert!(!directories.contains_key("droid"), "{directories:?}");
    assert!(!directories.contains_key("claude"), "{directories:?}");
    assert!(directories.contains_key("codex"), "{directories:?}");
}

#[test]
fn a_launch_follows_its_spaces_environment_below_the_tools_own() {
    let config = crate::config::Config::from_toml(
        "[agents.profiles.claude-work]\nbase = 'claude'\nenv = { CLAUDE_CONFIG_DIR = '~/.claude-work' }\n",
    )
    .unwrap();
    let settings = config.resolve(&Default::default()).unwrap();
    let space = BTreeMap::from([("CLAUDE_CONFIG_DIR".to_owned(), "/space/claude".into())]);
    let launch = |name: &str| {
        let agent = Agent::unchecked(name.to_owned());
        launch_directory(&settings, &agent, &space, Path::new("/home"))
            .unwrap()
            .unwrap()
    };
    assert_eq!(launch("claude").path, Path::new("/space/claude/skills"));
    assert_eq!(launch("claude-work").path, home(".claude-work/skills"));
    let unknown = Agent::unchecked("happy-claude".to_owned());
    assert_eq!(
        launch_directory(&settings, &unknown, &space, Path::new("/home")).unwrap(),
        None
    );
}
