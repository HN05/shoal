use super::*;

const WHAT: &str = "sources with a skills table";

fn sources(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn chosen(name: &str) -> Choice {
    Choice::Source(name.to_owned())
}

#[test]
fn the_only_source_needs_no_choice() {
    let choice = choose(sources(&["mac"]), None, Some("other"), WHAT).unwrap();
    assert_eq!(choice, chosen("mac"));
}

#[test]
fn a_named_source_wins_over_the_default() {
    let choice = choose(sources(&["mac", "team"]), Some("team"), Some("mac"), WHAT);
    assert_eq!(choice.unwrap(), chosen("team"));
}

#[test]
fn the_default_decides_among_several_it_is_one_of() {
    let candidates = sources(&["mac", "team"]);
    let choice = choose(candidates.clone(), None, Some("mac"), WHAT).unwrap();
    assert_eq!(choice, chosen("mac"));
    let choice = choose(candidates.clone(), None, Some("gone"), WHAT).unwrap();
    assert_eq!(choice, Choice::Ask(candidates.clone()));
    assert_eq!(
        choose(candidates.clone(), None, None, WHAT).unwrap(),
        Choice::Ask(candidates)
    );
}

#[test]
fn an_unknown_or_missing_source_is_refused_with_the_candidates() {
    let refusal = choose(sources(&["mac", "team"]), Some("work"), None, WHAT).unwrap_err();
    let refusal = format!("{refusal:#}");
    assert!(refusal.contains("mac, team"), "{refusal}");
    let refusal = format!("{:#}", choose(Vec::new(), None, None, WHAT).unwrap_err());
    assert!(refusal.contains(WHAT), "{refusal}");
}
