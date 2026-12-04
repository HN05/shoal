use super::*;
use shoal_core::config::{Config, repo::ConfigLayers};

fn settings(text: &str) -> Effective {
    let config = Config::from_toml(text).unwrap();
    config.resolve(&ConfigLayers::default()).unwrap()
}

fn agent(name: &str) -> Agent {
    name.parse().unwrap()
}

#[test]
fn a_contribution_without_an_agent_or_with_a_known_one_registers() {
    let settings = settings("");
    check_agent(&settings, None).unwrap();
    check_agent(&settings, Some(&agent("codex"))).unwrap();
}

#[test]
fn a_contribution_refuses_an_agent_no_command_starts() {
    let error = check_agent(&settings(""), Some(&agent("mystery"))).unwrap_err();
    assert!(format!("{error:#}").contains("mystery"), "{error:#}");
}

#[test]
fn a_contribution_refuses_an_agent_the_settings_turn_off() {
    let settings = settings("[agents.codex]\nenabled = false\n");
    let error = check_agent(&settings, Some(&agent("codex"))).unwrap_err();
    assert!(
        format!("{error:#}").contains("cannot start codex"),
        "{error:#}"
    );
}
