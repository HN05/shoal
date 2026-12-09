use super::*;

#[test]
fn a_spelling_names_the_selector_it_meant() {
    let refusal = Refusal::Spelling {
        text: "space12".into(),
        right: "s12".into(),
    };
    assert_eq!(refusal.to_string(), "say `s12`, not `space12`");
}

#[test]
fn an_owner_refusal_names_the_owner_and_an_example() {
    let refusal = Refusal::Owner {
        text: "s3/pr4".into(),
        kind: Kind::Pr,
        owner: Some(Kind::Repository),
    };
    let message = refusal.to_string();
    assert!(
        message.contains("a PR belongs to a repository"),
        "{message}"
    );
    assert!(message.contains("r1/pr2"), "{message}");
}

#[test]
fn an_unknown_prefix_lists_the_prefixes() {
    let refusal = Refusal::Prefix {
        text: "x1".into(),
        letters: "x".into(),
    };
    let message = refusal.to_string();
    for kind in Kind::ALL {
        let entry = format!("{} for", kind.prefix());
        assert!(message.contains(&entry), "{message}");
    }
}
