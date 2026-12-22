use super::*;

fn tiers(toml: &str) -> AgentTiers {
    #[derive(Deserialize)]
    struct Written {
        ranking: AgentTiers,
    }
    toml::from_str::<Written>(toml).unwrap().ranking
}

#[test]
fn a_tier_is_a_profile_or_a_list_of_equals() {
    let read = tiers(r#"ranking = [["claude-work", "codex"], "sonnet"]"#);
    let names: Vec<Vec<&str>> = (read.tiers().iter())
        .map(|tier| tier.agents().iter().map(Agent::name).collect())
        .collect();
    assert_eq!(names, [vec!["claude-work", "codex"], vec!["sonnet"]]);
    assert_eq!(read.tier_of(&Agent::from("sonnet")), Some(1));
}

#[test]
fn a_tier_of_one_writes_its_name_alone() {
    let read = tiers(r#"ranking = [["a", "b"], ["c"]]"#);
    let written = serde_json::to_string(&read).unwrap();
    assert_eq!(written, r#"[["a","b"],"c"]"#);
}

#[test]
fn validation_refuses_a_profile_in_two_places_and_an_empty_tier() {
    let refusal = |written: &str| tiers(written).validate().unwrap_err().to_string();
    let twice = refusal(r#"ranking = [["a", "b"], "a"]"#);
    assert!(twice.contains("more than one place"), "{twice}");
    let empty = refusal(r#"ranking = [[], "a"]"#);
    assert!(empty.contains("needs a profile"), "{empty}");
    let invalid = tiers(r#"ranking = ["Claude Work"]"#).validate();
    assert!(invalid.is_err());
}
