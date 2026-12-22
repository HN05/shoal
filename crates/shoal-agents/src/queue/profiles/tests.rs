use shoal_protocol::agent_tiers::AgentTier;

use super::*;

/// `work` and `personal` are Claude Code profiles, `codex` a Codex one.
fn harness(agent: &Agent) -> Option<String> {
    let claude = ["work", "personal"].contains(&agent.name());
    Some(if claude { "claude" } else { "codex" }.to_owned())
}

fn tiers(written: &[&[&str]]) -> AgentTiers {
    let tier =
        |names: &&[&str]| AgentTier::new(names.iter().map(|name| Agent::from(*name)).collect());
    AgentTiers::new(written.iter().map(tier).collect())
}

fn launch(entry: &str, agent: &str, keeps_harness: bool) -> Ranked {
    Ranked {
        entry: QueueEntryId::from(entry.to_owned()),
        repository: None,
        mode: ModeName::DEFAULT,
        agent: agent.into(),
        own: SpaceAgentSettings::default(),
        model: None,
        keeps_harness,
        row: 0,
    }
}

/// The profile each of `launches` changes to under `written` tiers, with
/// `unavailable` profiles and `running` agents.
fn assigned(
    written: &[&[&str]],
    launches: &[Ranked],
    unavailable: &[&str],
    running: &[(&str, usize)],
) -> Vec<(String, String)> {
    let tiers = tiers(written);
    let available = |agent: &Agent| !unavailable.contains(&agent.name());
    let running = (running.iter())
        .map(|(agent, count)| (Agent::from(*agent), *count))
        .collect();
    let profile = |launch: &Ranked, running: &HashMap<Agent, usize>| {
        ranked_profile(&tiers, launch, &harness, &available, running)
    };
    (assign(launches, running, profile).into_iter())
        .map(|(launch, agent)| (launch.entry.to_string(), agent.name().to_owned()))
        .collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    (expected.iter())
        .map(|(entry, agent)| ((*entry).to_owned(), (*agent).to_owned()))
        .collect()
}

#[test]
fn a_launch_a_usage_limit_holds_moves_to_a_free_profile() {
    let launches = [launch("q1", "work", false)];
    let moved = assigned(&[&["work"], &["codex"]], &launches, &["work"], &[]);
    assert_eq!(moved, pairs(&[("q1", "codex")]));
}

#[test]
fn the_launches_of_one_pass_spread_across_a_tier() {
    let launches = [launch("q1", "work", false), launch("q2", "work", false)];
    let spread = assigned(&[&["work", "codex"]], &launches, &[], &[]);
    assert_eq!(spread, pairs(&[("q2", "codex")]));
    let busy = assigned(&[&["work", "codex"]], &launches, &[], &[("work", 3)]);
    assert_eq!(busy, pairs(&[("q1", "codex"), ("q2", "codex")]));
}

#[test]
fn a_launch_that_keeps_its_harness_moves_only_within_it() {
    let launches = [launch("q1", "work", true)];
    let written: &[&[&str]] = &[&["work", "codex"], &["personal"]];
    let kept = assigned(written, &launches, &["work"], &[]);
    assert_eq!(kept, pairs(&[("q1", "personal")]));
}

#[test]
fn a_launch_without_an_available_profile_keeps_its_own() {
    let launches = [launch("q1", "work", false)];
    let kept = assigned(&[&["work", "codex"]], &launches, &["work", "codex"], &[]);
    assert!(kept.is_empty(), "{kept:?}");
}
