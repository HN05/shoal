use serde_json::json;

use super::*;

#[test]
fn a_listed_blocker_keeps_the_id_that_removes_it() {
    let issue = json!({"id": 9001, "number": 3, "state": "open",
        "repository_url": "https://ghe.example/api/v3/repos/other/repo"});
    assert_eq!(
        listed(&issue).unwrap(),
        Listed {
            path: "other/repo".into(),
            kind: LinkKind::Issue,
            number: 3,
            open: true,
            id: Some(9001),
        }
    );
    let closed = json!({"id": 9002, "number": 4, "state": "closed",
        "repository_url": "https://api.github.com/repos/team/repo"});
    let closed = listed(&closed).unwrap();
    assert_eq!((closed.path.as_str(), closed.open), ("team/repo", false));
}
