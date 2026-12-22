use super::*;

fn settings(text: &str) -> Effective {
    let config = shoal_core::test_support::global_config(text);
    config.resolve(&Default::default()).unwrap()
}

#[test]
fn the_gate_takes_the_first_profile_of_its_tiers_and_falls_back_on_the_next() {
    let ranked = settings("[agents]\nranking = [['codex', 'claude']]\n");
    let (agent, fallback) = gate_agents(&ranked).unwrap();
    assert_eq!(
        (agent.name(), fallback.as_ref().map(Agent::name)),
        ("codex", Some("claude"))
    );
    let named = settings("[agents]\nranking = ['codex', 'claude']\n[gate]\nagent = 'claude'\n");
    let (agent, fallback) = gate_agents(&named).unwrap();
    assert_eq!(
        (agent.name(), fallback.as_ref().map(Agent::name)),
        ("claude", Some("codex"))
    );
    let own =
        settings("[agents]\nranking = ['codex']\n[gate]\nagent = 'codex'\nranking = ['claude']\n");
    let (agent, fallback) = gate_agents(&own).unwrap();
    assert_eq!(
        (agent.name(), fallback.as_ref().map(Agent::name)),
        ("codex", Some("claude"))
    );
    let alone = settings("[agents]\ndefault = 'codex'\n");
    assert_eq!(gate_agents(&alone).unwrap().1, None);
}
