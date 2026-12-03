use super::*;

/// Targets as reviews' rows keep them, which take every part of their shape.
pub(super) fn targets() -> Vec<Stored> {
    let targets = serde_json::json!([
        {"kind": "workspace"},
        {
            "kind": "pr", "url": "https://forge.example/team/repo/pulls/12",
            "head": "topic", "base": "main", "post": true,
        },
    ]);
    serde_json::from_value(targets).unwrap()
}

#[test]
fn a_target_reads_back_as_its_column_keeps_it() {
    let pr = ReviewTarget::Pr {
        url: "https://forge.example/team/repo/pulls/8".parse().unwrap(),
        head: "topic".into(),
        base: "main".into(),
        post: true,
    };
    for target in [pr, ReviewTarget::Workspace] {
        assert_eq!(read(column(&target)), target);
    }
}
