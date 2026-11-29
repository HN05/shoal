use super::*;

/// Targets as reviews' rows keep them, which take every part of their shape.
pub(super) fn targets() -> Vec<Stored> {
    let targets = serde_json::json!([
        {"kind": "workspace"},
        {"kind": "pr", "head": "topic", "base": "main", "post": true},
    ]);
    serde_json::from_value(targets).unwrap()
}

/// The target `text`, a `target` column's JSON, holds.
fn decoded(text: &str) -> Json<TargetRecord> {
    Json::new(Json::<TargetRecord>::decode(text).unwrap())
}

#[test]
fn a_pr_target_keeps_its_url_in_its_column_alone() {
    let url: ItemRef = "https://forge.example/team/repo/pulls/8".parse().unwrap();
    let target = ReviewTarget::Pr {
        url: url.clone(),
        head: "topic".into(),
        base: "main".into(),
        post: true,
    };
    let (column, json) = columns(&target);
    assert_eq!(column, Some(&url));
    assert_eq!(read(Some(url.clone()), json).unwrap(), target);
}

#[test]
fn a_workspace_target_has_no_url() {
    let (column, json) = columns(&ReviewTarget::Workspace);
    assert_eq!(column, None);
    assert_eq!(read(None, json).unwrap(), ReviewTarget::Workspace);
}

#[test]
fn a_target_whose_url_does_not_fit_its_kind_is_refused() {
    let url: ItemRef = "https://forge.example/team/repo/pulls/8".parse().unwrap();
    assert!(read(Some(url), decoded(r#"{"kind":"workspace"}"#)).is_err());
    let pr = r#"{"kind":"pr","head":"topic","base":"main","post":false}"#;
    assert!(read(None, decoded(pr)).is_err());
}
