use super::StoredFile;

/// Files as alerts' rows keep them, which take every part of their shape.
pub(super) fn files() -> Vec<Vec<StoredFile>> {
    let files = serde_json::json!([
        [
            {"id": 3, "space": "work", "name": "report.md", "title": "Findings",
                "machine": "laptop"},
            {"id": 4, "space": "work", "name": "chart.png", "path": "/state/files/4"},
        ],
        [],
    ]);
    serde_json::from_value(files).unwrap()
}
