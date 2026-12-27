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
    let choice = choice(written, ProfileSwitch::Any);
    launch_profile(&choice, &standing).map(|agent| agent.name().to_owned())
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
    let worker = settings.agent_choice(&ModeName::DEFAULT, &none, None);
    assert_eq!(worker.tiers, tiers(&[&["claude"]]));
    assert_eq!(
        (worker.switch, worker.switch_after),
        (ProfileSwitch::Any, Duration::from_secs(600))
    );
    let plan = settings.agent_choice(&ModeName::PLAN, &none, None);
    assert_eq!(
        (plan.tiers, plan.switch),
        (tiers(&[&["codex", "claude"]]), ProfileSwitch::Harness)
    );
    let own = SpaceAgentSettings {
        tiers: Some(tiers(&[&["sonnet"]])),
        switch: Some(ProfileSwitch::Off),
        ..Default::default()
    };
    let space = settings.agent_choice(&ModeName::PLAN, &own, None);
    assert_eq!(
        (space.tiers, space.switch),
        (tiers(&[&["sonnet"]]), ProfileSwitch::Off)
    );
}

#[test]
fn without_tiers_the_default_agent_is_the_one_tier() {
    let settings = settings("[agents]\ndefault = 'codex'\n");
    let choice = settings.agent_choice(&ModeName::DEFAULT, &SpaceAgentSettings::default(), None);
    assert_eq!(choice.tiers, tiers(&[&["codex"]]));
}

fn choice(written: &[&[&str]], switch: ProfileSwitch) -> AgentChoice {
    AgentChoice {
        tiers: tiers(written),
        avoided: BTreeSet::new(),
        switch,
        switch_after: Duration::from_secs(30 * 60),
    }
}

/// `work` and `personal` are Claude Code profiles, `codex` and `mini` Codex
/// ones.
fn harness(agent: &Agent) -> Option<String> {
    let claude = ["work", "personal", "sonnet"].contains(&agent.name());
    Some(if claude { "claude" } else { "codex" }.to_owned())
}

fn candidates(choice: &AgentChoice, current: &str) -> Vec<(String, Continues, bool)> {
    (switch_candidates(choice, &Agent::from(current), &harness).into_iter())
        .map(|candidate| {
            (
                candidate.agent.name().to_owned(),
                candidate.continues,
                candidate.at_once,
            )
        })
        .collect()
}

#[test]
fn candidates_take_the_own_harness_first_in_each_tier_and_never_a_higher_tier() {
    let written: &[&[&str]] = &[&["codex", "work", "personal"], &["mini", "sonnet"]];
    let any = choice(written, ProfileSwitch::Any);
    let from_work = candidates(&any, "work");
    assert_eq!(
        from_work,
        [
            ("personal".to_owned(), Continues::Resumes, true),
            ("codex".to_owned(), Continues::HandsOff, false),
            ("sonnet".to_owned(), Continues::Resumes, false),
            ("mini".to_owned(), Continues::HandsOff, false),
        ]
    );
    let from_sonnet = candidates(&any, "sonnet");
    assert_eq!(
        from_sonnet,
        [("mini".to_owned(), Continues::HandsOff, false)]
    );
}

#[test]
fn harness_keeps_the_own_harness_and_off_keeps_none() {
    let written: &[&[&str]] = &[&["codex", "work", "personal"], &["mini", "sonnet"]];
    let names = |switch| -> Vec<String> {
        (candidates(&choice(written, switch), "work").into_iter())
            .map(|(name, _, _)| name)
            .collect()
    };
    assert_eq!(names(ProfileSwitch::Harness), ["personal", "sonnet"]);
    assert!(names(ProfileSwitch::Off).is_empty());
}

#[test]
fn an_agent_outside_the_tiers_may_take_any_tier() {
    let any = choice(&[&["work"], &["codex"]], ProfileSwitch::Any);
    let names: Vec<_> = candidates(&any, "personal")
        .into_iter()
        .map(|(name, ..)| name)
        .collect();
    assert_eq!(names, ["work", "codex"]);
}

#[test]
fn only_a_resume_in_the_own_tier_switches_before_a_near_reset() {
    let written: &[&[&str]] = &[&["work", "personal", "codex"], &["mini"]];
    let any = choice(written, ProfileSwitch::Any);
    let listed = switch_candidates(&any, &Agent::from("work"), &harness);
    let now = UnixTime::from_seconds(1_000_000);
    let limited = |minutes: u64, user_waits| Limited {
        until: Some(now + Duration::from_secs(minutes * 60)),
        now,
        user_waits,
    };
    let picked = |available: &[&str], limited: &Limited| {
        let available = |agent: &Agent| available.contains(&agent.name());
        switch_profile(&listed, &available, limited, any.switch_after)
            .map(|candidate| candidate.agent.name().to_owned())
    };
    let all = ["personal", "codex", "mini"];
    assert_eq!(
        picked(&all, &limited(10, false)).as_deref(),
        Some("personal")
    );
    assert_eq!(picked(&["codex", "mini"], &limited(10, false)), None);
    assert_eq!(
        picked(&["codex", "mini"], &limited(10, true)).as_deref(),
        Some("codex")
    );
    assert_eq!(
        picked(&["codex", "mini"], &limited(60, false)).as_deref(),
        Some("codex")
    );
    assert_eq!(
        picked(&["mini"], &limited(60, false)).as_deref(),
        Some("mini")
    );
    assert_eq!(picked(&[], &limited(60, false)), None);
}

/// Claude Code's `claude` and `sonnet`, which the user counts as one agent
/// with the Claude model `proxied` runs behind Codex, and `codex`.
const FAMILIES: &str = "[agents]\nranking = [['claude', 'sonnet', 'proxied', 'codex'], 'low']\n\
     [agents.profiles.sonnet]\nbase = 'claude'\n\
     [agents.profiles.proxied]\nbase = 'codex'\nfamily = 'claude'\n\
     [agents.profiles.low]\nbase = 'codex'\n";

fn order(choice: &AgentChoice) -> Vec<Vec<&str>> {
    (choice.tiers.tiers().iter())
        .map(|tier| tier.agents().iter().map(Agent::name).collect())
        .collect()
}

#[test]
fn a_reviewer_avoids_the_family_of_the_agent_above_within_each_tier() {
    let settings = settings(FAMILIES);
    let none = SpaceAgentSettings::default();
    let below = |mode: &ModeName, parent: Option<&str>| {
        settings.agent_choice(mode, &none, parent.map(Agent::from).as_ref())
    };
    let of_claude = below(&ModeName::REVIEW, Some("sonnet"));
    assert_eq!(
        order(&of_claude),
        [vec!["codex", "claude", "sonnet", "proxied"], vec!["low"]]
    );
    let of_codex = below(&ModeName::REVIEW, Some("codex"));
    assert_eq!(
        order(&of_codex),
        [vec!["claude", "sonnet", "proxied", "codex"], vec!["low"]]
    );
    let of_proxied = below(&ModeName::REVIEW, Some("proxied"));
    assert_eq!(order(&of_proxied), order(&of_claude));
    let unchanged = below(&ModeName::REVIEW, None);
    assert_eq!(
        order(&unchanged),
        [vec!["claude", "sonnet", "proxied", "codex"], vec!["low"]]
    );
    let worker = below(&ModeName::DEFAULT, Some("claude"));
    assert_eq!(order(&worker), order(&unchanged));
}

#[test]
fn a_profile_takes_the_family_of_its_base_unless_it_sets_its_own() {
    let settings = settings(
        "[agents.profiles.work]\nbase = 'claude'\nfamily = 'opus'\n\
         [agents.profiles.night]\nbase = 'work'\n\
         [agents.profiles.pi]\ncommand = ['pi']\n",
    );
    let family = |agent: &str| settings.family(&Agent::from(agent)).map(String::from);
    assert_eq!(family("work").as_deref(), Some("opus"));
    assert_eq!(family("night").as_deref(), Some("opus"));
    assert_eq!(family("claude").as_deref(), Some("claude"));
    assert_eq!(family("pi").as_deref(), Some("pi"));
    assert_eq!(family("unknown"), None);
}

#[test]
fn a_space_avoids_its_own_families_beside_its_parents() {
    let settings = settings(
        "[agents]\nranking = [['claude', 'codex', 'pi']]\n\
         [agents.profiles.pi]\ncommand = ['pi']\n",
    );
    let own = SpaceAgentSettings {
        avoid: ["claude".parse().unwrap()].into(),
        ..Default::default()
    };
    let alone = settings.agent_choice(&ModeName::DEFAULT, &own, None);
    assert_eq!(order(&alone), [["codex", "pi", "claude"]]);
    let codex = Agent::from("codex");
    let beside = settings.agent_choice(&ModeName::REVIEW, &own, Some(&codex));
    assert_eq!(order(&beside), [["pi", "claude", "codex"]]);
}

#[test]
fn a_launch_that_names_a_model_avoids_no_parent() {
    let parent = Agent::from("claude");
    assert_eq!(avoidable_parent(Some(&parent), None), Some(&parent));
    assert_eq!(avoidable_parent(Some(&parent), Some("opus")), None);
}

#[test]
fn config_turns_a_reviewers_avoidance_off() {
    let written = format!("{FAMILIES}[modes.review.agents]\navoid_parent_family = false\n");
    let settings = settings(&written);
    let parent = Agent::from("claude");
    let choice = settings.agent_choice(&ModeName::REVIEW, &Default::default(), Some(&parent));
    assert_eq!(order(&choice)[0], ["claude", "sonnet", "proxied", "codex"]);
}

#[test]
fn a_launch_takes_an_avoided_profile_once_no_other_of_its_tier_is_available() {
    let settings = settings(FAMILIES);
    let parent = Agent::from("claude");
    let choice = settings.agent_choice(&ModeName::REVIEW, &Default::default(), Some(&parent));
    let taken = |unavailable: &[&str], running: &[(&str, usize)]| {
        let running: HashMap<&str, usize> = running.iter().copied().collect();
        let standing = Standing {
            available: &|agent| !unavailable.contains(&agent.name()),
            running: &|agent| running.get(agent.name()).copied().unwrap_or(0),
        };
        launch_profile(&choice, &standing).map(|agent| agent.name().to_owned())
    };
    assert_eq!(taken(&[], &[("codex", 5)]).as_deref(), Some("codex"));
    assert_eq!(
        taken(&["codex"], &[("claude", 1)]).as_deref(),
        Some("sonnet")
    );
    let claudes = ["codex", "claude", "sonnet", "proxied"];
    assert_eq!(taken(&claudes, &[]).as_deref(), Some("low"));
}

#[test]
fn a_switch_keeps_the_own_harness_before_the_families_it_does_not_avoid() {
    let settings = settings(FAMILIES);
    let parent = Agent::from("claude");
    let choice = settings.agent_choice(&ModeName::REVIEW, &Default::default(), Some(&parent));
    let harness = |agent: &Agent| settings.harness(agent).map(str::to_owned);
    let names = |current: &str| -> Vec<String> {
        (switch_candidates(&choice, &Agent::from(current), &harness).into_iter())
            .map(|candidate| candidate.agent.name().to_owned())
            .collect()
    };
    assert_eq!(names("claude"), ["sonnet", "codex", "proxied", "low"]);
    assert_eq!(names("codex"), ["proxied", "claude", "sonnet", "low"]);
}
