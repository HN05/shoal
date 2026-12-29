use super::*;

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Grants {
    roots: Vec<String>,
}

fn parse(text: &str) -> Result<Policy<Grants>> {
    Policy::parse(text)
}

fn user(uid: &str) -> String {
    format!("[[users]]\nuid = {uid}\noperations = {{ roots = [\"/{uid}\"] }}\n")
}

#[test]
fn a_user_gets_their_own_grants_and_others_none() {
    let policy = parse(&(user("1000") + &user("1001"))).unwrap();

    let roots = |uid| policy.grants(uid).map(|grants| grants.roots.join(","));
    assert_eq!(roots(1000).as_deref(), Some("/1000"));
    assert_eq!(roots(1001).as_deref(), Some("/1001"));
    assert_eq!(roots(1002), None);
    assert_eq!(roots(0), None);
}

#[test]
fn an_empty_policy_serves_nobody() {
    assert!(parse("").unwrap().grants(1000).is_none());
}

#[test]
fn a_policy_that_is_not_plain_serves_nobody() {
    for text in [
        user("0"),
        user("65534"),
        user("-1"),
        user("1000") + &user("1000"),
        "[[users]]\nuid = 1000\n".to_owned(),
        "[[users]]\nuid = 1000\noperations = { roots = [], more = 1 }".to_owned(),
        "everyone = true".to_owned(),
        "[[users]".to_owned(),
    ] {
        assert!(parse(&text).is_err(), "{text}");
    }
}
