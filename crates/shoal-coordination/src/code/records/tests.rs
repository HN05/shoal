use super::*;

/// A reference's record with each optional field present, and one
/// without.
pub(super) fn records() -> Vec<StoredCode> {
    vec![
        StoredCode {
            id: 1,
            post_id: 1,
            space_id: "work".into(),
            repository_id: "repo".into(),
            space_name: SpaceName::from("worker"),
            commit: Some(CommitId::from("4b825dc642cb6eb9a060e54bf8d69288fbee4904")),
            path: "src/lib.rs".into(),
            lines: Some(Lines { start: 1, end: 1 }),
            blob: Some("e69de29bb2d1d6434b8b29ae775ad8c2e48c5391".into()),
            snippet: Some("fn lex() {}".into()),
            latest_path: "src/lexer.rs".into(),
            latest_lines: Some(Lines { start: 2, end: 2 }),
            latest_blob: Some("5716ca5987cbf97d6bb54920bea6adde242d87e6".into()),
            state: CodeState::Changed,
        },
        StoredCode {
            id: 2,
            post_id: 1,
            space_id: "work".into(),
            repository_id: "repo".into(),
            space_name: SpaceName::from("worker"),
            commit: None,
            path: "docs".into(),
            lines: None,
            blob: None,
            snippet: None,
            latest_path: "docs".into(),
            latest_lines: None,
            latest_blob: None,
            state: CodeState::Unchanged,
        },
        StoredCode {
            id: 3,
            post_id: 1,
            space_id: "work".into(),
            repository_id: "repo".into(),
            space_name: SpaceName::from("worker"),
            commit: None,
            path: "gone.rs".into(),
            lines: None,
            blob: None,
            snippet: None,
            latest_path: "gone.rs".into(),
            latest_lines: None,
            latest_blob: None,
            state: CodeState::Outdated,
        },
    ]
}

#[test]
fn code_followed_on_meanwhile_is_not_followed_again_from_where_it_was() {
    let from = CodeAt {
        path: "lib.rs".into(),
        lines: None,
        blob: Some("a".into()),
    };
    assert!(followed_from("lib.rs", Some(&"a".into()), &from));
    assert!(!followed_from("lib.rs", Some(&"b".into()), &from));
    assert!(!followed_from("main.rs", Some(&"a".into()), &from));
    assert!(!followed_from("lib.rs", None, &from));
}

#[test]
fn each_kept_version_is_listed_once_in_order() {
    let kept = versions(
        records(),
        vec![
            "0a".into(),
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391".into(),
        ],
    );
    assert_eq!(
        kept,
        [
            "0a",
            "5716ca5987cbf97d6bb54920bea6adde242d87e6",
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        ]
    );
}
