use super::*;
use shoal_core::config::repo::parse;
use shoal_protocol::config::repo::ConfigLayer;

fn global(text: &str) -> Config {
    Config::from_toml(text).unwrap()
}

fn local(text: &str) -> ConfigLayers {
    ConfigLayers {
        local_config: parse(text).unwrap(),
        ..Default::default()
    }
}

fn settings(text: &str) -> Effective {
    global(text).resolve(&ConfigLayers::default()).unwrap()
}

fn agent(name: &str) -> Agent {
    name.parse().unwrap()
}

#[test]
fn a_name_runs_its_command_else_names_an_agent() {
    let settings = settings("[commands]\ntest = [\"cargo\", \"test\"]\n");
    assert_eq!(
        named_command(&settings, "test"),
        NamedCommand::Command {
            argv: vec!["cargo".into(), "test".into()]
        }
    );
    assert_eq!(named_command(&settings, "claude"), NamedCommand::Agent);
    assert_eq!(named_command(&settings, "deploy"), NamedCommand::Unknown);
}

#[test]
fn an_agent_without_a_fork_template_neither_forks_nor_interrupts() {
    let settings = settings("[agents.profiles.custom]\ncommand = [\"custom\"]\n");
    assert_eq!(
        agent_abilities(&settings, &agent("custom")),
        AgentAbilities::default()
    );
}

#[test]
fn a_known_agent_forks_and_names_its_interrupt_key() {
    let abilities = agent_abilities(&settings(""), &agent("codex"));
    assert!(abilities.forks);
    assert_eq!(abilities.interrupt_key.as_deref(), Some("\x03"));
}

#[test]
fn a_command_names_the_layer_that_defines_it() {
    let global = global("[commands]\nlint = [\"global\"]\ntest = [\"global\"]\n");
    let layers = local("[commands]\ntest = [\"local\"]\n");
    let definitions = command_definitions(&global, &layers).unwrap();
    let found: Vec<_> = (definitions.iter())
        .map(|definition| {
            (
                definition.name.as_str(),
                definition.argv[0].as_str(),
                definition.layer,
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("lint", "global", ConfigLayer::GlobalConfig),
            ("test", "local", ConfigLayer::LocalConfig),
        ]
    );
}

#[test]
fn a_report_warns_of_an_ignored_worktree_file() {
    let layers = ConfigLayers {
        rejected_worktree_file: Some("unknown key".into()),
        ..Default::default()
    };
    let report = config_report(&global(""), &layers).unwrap();
    assert!(!report.entries.is_empty());
    assert_eq!(
        report.warnings,
        ["the worktree's config file is ignored: unknown key"]
    );
}
