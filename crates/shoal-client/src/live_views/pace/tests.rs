use serde_json::{Value, json};

use super::*;

fn pace(path: &str, shown: Value) -> Pace {
    let paths = Path::parse_all(path).unwrap();
    let shown: Vec<EntityView> = serde_json::from_value(shown).unwrap();
    Pace::of(&paths, &shown)
}

fn space(prs: Value) -> Value {
    json!({"kind": "space", "name": "api", "chat": false, "status": "working", "prs": prs})
}

#[test]
fn paths_through_what_a_forge_holds_spare_it() {
    for path in [
        "pr3",
        "pr3/s",
        "r1/pr",
        "r1/pr:failing/s",
        "i4/s/name",
        "s3/pr",
        "r1/branches",
    ] {
        assert_eq!(pace(path, json!([])), FORGE, "{path}");
    }
    for path in ["s", "s3/t", "m/name", "r1/s", "r/name", "s3/progress"] {
        assert_eq!(pace(path, json!([])), RECORDS, "{path}");
    }
}

#[test]
fn a_space_spares_the_forge_once_it_links_prs() {
    let entity = json!({"kind": "space", "id": "three", "name": "api"});
    let lined = |prs| json!([{"entity": entity, "line": space(prs)}]);
    let detailed = |prs| {
        let line = json!({"selector": "s3", "line": space(prs)});
        json!([{"entity": entity, "details": {"overview": {"line": line}}}])
    };
    let prs = || json!([{"selector": "pr7", "state": {}}]);
    assert_eq!(pace("s", lined(json!([]))), RECORDS);
    assert_eq!(pace("s", lined(prs())), FORGE);
    assert_eq!(pace("s3", detailed(json!([]))), RECORDS);
    assert_eq!(pace("s3", detailed(prs())), FORGE);
}

#[test]
fn a_repository_spares_the_forge_unless_only_its_name_shows() {
    let entity = json!({"kind": "repository", "id": "one", "name": "shoal"});
    let line = json!({"kind": "repository", "name": "shoal", "spaces": 2});
    assert_eq!(pace("r", json!([{"entity": entity, "line": line}])), FORGE);
    assert_eq!(pace("r/name", json!([{"entity": entity}])), RECORDS);
}

#[test]
fn posts_spare_the_forge_only_on_an_issue_or_pr() {
    let item =
        json!({"kind": "item_post", "url": "https://forge.example/a/b/pulls/3", "number": 1});
    let thread =
        json!({"kind": "thread_post", "thread": {"space_number": 1, "item": 2}, "number": 1});
    assert_eq!(pace("pr3/post1", json!([{"entity": item}])), FORGE);
    assert_eq!(pace("s1/t2/post1", json!([{"entity": thread}])), RECORDS);
}
