use super::*;

pub(super) fn deletions() -> Vec<Deletion> {
    vec![
        Deletion {
            space_id: "work".into(),
            repository_id: Some("repo".into()),
            removed_at: UnixTime::from_seconds(40),
        },
        Deletion {
            space_id: "chat".into(),
            repository_id: None,
            removed_at: UnixTime::from_seconds(50),
        },
    ]
}
