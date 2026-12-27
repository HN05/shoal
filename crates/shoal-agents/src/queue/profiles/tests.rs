use super::*;

/// `work` and `personal` are Claude Code profiles, `codex` a Codex one.
fn harness(agent: &Agent) -> Option<String> {
    let claude = ["work", "personal"].contains(&agent.name());
    Some(if claude { "claude" } else { "codex" }.to_owned())
}

/// The choice of a launch below a space that runs `parent`, whose family it
/// avoids, among the `written` tiers of these profiles.
fn choice(written: &[&[&str]], parent: Option<&str>) -> AgentChoice {
    let text = format!(
        "[agents]\nranking = {written:?}\n[agents.profiles.work]\nbase = 'claude'\n\
         [agents.profiles.personal]\nbase = 'claude'\n"
    );
    let settings = crate::config::Config::from_toml(&text)
        .and_then(|config| config.resolve(&Default::default()))
        .unwrap();
    let parent = parent.map(Agent::from);
    settings.agent_choice(&ModeName::REVIEW, &Default::default(), parent.as_ref())
}

fn launch(entry: &str, agent: &str, keeps_harness: bool) -> Ranked {
    Ranked {
        entry: QueueEntryId::from(entry.to_owned()),
        repository: None,
        mode: ModeName::DEFAULT,
        agent: agent.into(),
        own: SpaceAgentSettings::default(),
        space: None,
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
    assigned_under(&choice(written, None), launches, unavailable, running)
}

fn assigned_under(
    choice: &AgentChoice,
    launches: &[Ranked],
    unavailable: &[&str],
    running: &[(&str, usize)],
) -> Vec<(String, String)> {
    let available = |agent: &Agent| !unavailable.contains(&agent.name());
    let running = (running.iter())
        .map(|(agent, count)| (Agent::from(*agent), *count))
        .collect();
    let profile = |launch: &Ranked, running: &HashMap<Agent, usize>| {
        ranked_profile(choice, launch, &harness, &available, running)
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

#[test]
fn a_launch_that_avoids_its_parents_family_falls_back_to_it() {
    let launches = [launch("q1", "work", false)];
    let choice = choice(&[&["work", "personal", "codex"]], Some("work"));
    let busy = assigned_under(&choice, &launches, &[], &[("codex", 3)]);
    assert_eq!(busy, pairs(&[("q1", "codex")]));
    let fallen_back = assigned_under(&choice, &launches, &["codex"], &[("work", 1)]);
    assert_eq!(fallen_back, pairs(&[("q1", "personal")]));
}
