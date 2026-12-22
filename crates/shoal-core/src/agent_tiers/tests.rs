use std::collections::HashMap;

use super::*;

fn tiers(written: &[&[&str]]) -> AgentTiers {
    let tier =
        |names: &&[&str]| AgentTier::new(names.iter().map(|name| Agent::from(*name)).collect());
    AgentTiers::new(written.iter().map(tier).collect())
}

fn chosen(written: &[&[&str]], unavailable: &[&str], running: &[(&str, usize)]) -> Option<String> {
    let running: HashMap<&str, usize> = running.iter().copied().collect();
    let standing = Standing {
        available: &|agent| !unavailable.contains(&agent.name()),
        running: &|agent| running.get(agent.name()).copied().unwrap_or(0),
    };
    launch_profile(&tiers(written), &standing).map(|agent| agent.name().to_owned())
}

#[test]
fn a_launch_takes_the_least_busy_profile_of_the_best_tier() {
    let written: &[&[&str]] = &[&["work", "codex"], &["sonnet"]];
    assert_eq!(chosen(written, &[], &[]).as_deref(), Some("work"));
    assert_eq!(
        chosen(written, &[], &[("work", 2), ("codex", 1)]).as_deref(),
        Some("codex")
    );
}

#[test]
fn a_launch_passes_over_a_tier_without_an_available_profile() {
    let written: &[&[&str]] = &[&["work", "codex"], &["sonnet"]];
    assert_eq!(
        chosen(written, &["work"], &[("codex", 5)]).as_deref(),
        Some("codex")
    );
    assert_eq!(
        chosen(written, &["work", "codex"], &[]).as_deref(),
        Some("sonnet")
    );
    assert_eq!(chosen(written, &["work", "codex", "sonnet"], &[]), None);
}

fn settings(text: &str) -> Effective {
    let config = crate::config::Config::from_toml(text).unwrap();
    config
        .resolve(&crate::config::repo::ConfigLayers::default())
        .unwrap()
}

#[test]
fn a_space_overrides_its_mode_which_overrides_the_agents_table() {
    let settings = settings(
        "[agents]\ndefault = 'codex'\nranking = ['claude']\nswitch_after_minutes = 10\n\
         [modes.plan.agents]\nranking = [['codex', 'claude']]\nswitch = 'harness'\n",
    );
    let none = SpaceAgentSettings::default();
    let worker = settings.agent_choice(&ModeName::DEFAULT, &none);
    assert_eq!(worker.tiers, tiers(&[&["claude"]]));
    assert_eq!(
        (worker.switch, worker.switch_after),
        (ProfileSwitch::Any, Duration::from_secs(600))
    );
    let plan = settings.agent_choice(&ModeName::PLAN, &none);
    assert_eq!(
        (plan.tiers, plan.switch),
        (tiers(&[&["codex", "claude"]]), ProfileSwitch::Harness)
    );
    let own = SpaceAgentSettings {
        tiers: Some(tiers(&[&["sonnet"]])),
        switch: Some(ProfileSwitch::Off),
    };
    let space = settings.agent_choice(&ModeName::PLAN, &own);
    assert_eq!(
        (space.tiers, space.switch),
        (tiers(&[&["sonnet"]]), ProfileSwitch::Off)
    );
}

#[test]
fn without_tiers_the_default_agent_is_the_one_tier() {
    let settings = settings("[agents]\ndefault = 'codex'\n");
    let choice = settings.agent_choice(&ModeName::DEFAULT, &SpaceAgentSettings::default());
    assert_eq!(choice.tiers, tiers(&[&["codex"]]));
}
