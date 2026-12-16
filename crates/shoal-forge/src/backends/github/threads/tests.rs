use super::*;

#[test]
fn github_threads_carry_resolution_and_comments() {
    let node = json!({"id": "T_1", "isResolved": true, "resolvedBy": {"login": "ann"}, "comments": {
            "pageInfo": {"hasNextPage": true, "endCursor": "c1"},
            "nodes": [{"databaseId": 5}, {"databaseId": 9}]}});
    assert_eq!(
        thread_node(&node).unwrap(),
        GitHubThread {
            node: "T_1".into(),
            resolved: true,
            resolver: Some("ann".into()),
            comments: vec![CommentId::new(5), CommentId::new(9)],
        }
    );
    assert!(thread_node(&json!({"id": "T_2"})).is_err());
}

#[test]
fn threads_are_found_from_any_of_their_comments() {
    let threads = [GitHubThread {
        node: "T_1".into(),
        resolved: false,
        resolver: None,
        comments: vec![CommentId::new(5), CommentId::new(9)],
    }];
    let found = thread(&threads, CommentId::new(9)).unwrap();
    assert_eq!(
        (found.first.get(), found.replies, found.resolved),
        (5, 1, Some(false))
    );
    assert!(thread(&threads, CommentId::new(6)).is_none());
}
