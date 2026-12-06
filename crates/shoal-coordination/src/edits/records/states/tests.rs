use shoal_protocol::code::Lines;

use super::*;

/// An edit that following moved into another file, one claimed where it
/// was made, and one whose code is gone.
pub(super) fn samples() -> Vec<StoredState> {
    vec![
        StoredState {
            author: EditAuthor::Agent,
            latest: CodeAt {
                path: "src/main.rs".into(),
                lines: Some(Lines { start: 7, end: 9 }),
                blob: Some("5716ca5987cbf97d6bb54920bea6adde242d87e6".into()),
            },
            state: CodeState::Changed,
        },
        StoredState {
            author: EditAuthor::Mixed,
            latest: CodeAt {
                path: "src/lib.rs".into(),
                lines: Some(Lines { start: 10, end: 10 }),
                blob: Some("e69de29bb2d1d6434b8b29ae775ad8c2e48c5391".into()),
            },
            state: CodeState::Unchanged,
        },
        StoredState {
            author: EditAuthor::Others,
            latest: CodeAt {
                path: "logo.png".into(),
                lines: None,
                blob: None,
            },
            state: CodeState::Outdated,
        },
    ]
}
