use super::*;

/// Files of each source, which take every part of their record's shape.
pub(super) fn files() -> Vec<StoredSpaceFile> {
    let sources = ["message", "added", "result", "alert", "thread", "handoff"];
    let mut files: Vec<StoredSpaceFile> = (sources.iter())
        .map(|source| {
            serde_json::from_value(serde_json::json!({
                "space": "work", "source": source, "name": "notes.md", "bytes": 12,
                "created_at": 1,
            }))
            .unwrap()
        })
        .collect();
    files[1].title = Some("Notes".to_owned());
    files
}
