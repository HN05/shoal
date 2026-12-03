use super::*;

#[test]
fn an_origin_names_its_kind() {
    let clash = SkillOrigin::Clash {
        sources: vec!["team".into(), "personal".into()],
        built_in: false,
    };
    assert_eq!(
        serde_json::to_value(&clash).unwrap(),
        serde_json::json!({"kind": "clash", "sources": ["team", "personal"], "built_in": false})
    );
    let source = SkillOrigin::Source {
        source: "team".into(),
    };
    assert_eq!(
        serde_json::to_value(&source).unwrap(),
        serde_json::json!({"kind": "source", "source": "team"})
    );
}
