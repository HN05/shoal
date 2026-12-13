use super::*;
use shoal_core::config::{Config, repo::ConfigLayers};

fn settings(text: &str) -> Effective {
    let config = Config::from_toml(text).unwrap();
    config.resolve(&ConfigLayers::default()).unwrap()
}

fn agent(name: &str) -> Agent {
    name.parse().unwrap()
}

/// Agents whose programs `PATH` has, or lacks.
const AGENTS: &str = "[agents.profiles.present]\ncommand = ['sh']\n[agents.profiles.absent]\ncommand = ['no-such-agent']\n";

fn path() -> &'static OsStr {
    OsStr::new("/usr/bin:/bin")
}

#[test]
fn a_contribution_without_an_agent_or_with_an_installed_one_registers() {
    let settings = settings(AGENTS);
    check_agent(&settings, None, path()).unwrap();
    check_agent(&settings, Some(&agent("present")), path()).unwrap();
}

#[test]
fn a_contribution_refuses_an_agent_whose_programs_are_missing() {
    let error = check_agent(&settings(AGENTS), Some(&agent("absent")), path()).unwrap_err();
    assert!(format!("{error:#}").contains("no-such-agent"), "{error:#}");
}

#[test]
fn a_contribution_refuses_an_agent_no_command_starts() {
    let error = check_agent(&settings(""), Some(&agent("mystery")), path()).unwrap_err();
    assert!(format!("{error:#}").contains("mystery"), "{error:#}");
}

#[test]
fn a_contribution_refuses_an_agent_the_settings_turn_off() {
    let settings = settings("[agents.profiles.codex]\nenabled = false\n");
    let error = check_agent(&settings, Some(&agent("codex")), path()).unwrap_err();
    assert!(
        format!("{error:#}").contains("cannot start codex"),
        "{error:#}"
    );
}
