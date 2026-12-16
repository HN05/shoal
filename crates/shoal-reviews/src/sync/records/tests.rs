use super::StoredLink;

/// Links' records, which take every part of their shape.
pub(super) fn links() -> Vec<StoredLink> {
    let links = serde_json::json!([
        {
            "thread": 4, "review": 5, "workspace_id": "work",
            "pull": "https://forge.example/team/repo/pulls/12",
            "forge": {"state": "pending", "path": "src/a.rs", "line": 7, "body": "**Nit** — Rename it"},
            "carried": [1],
        },
        {
            "thread": 6, "review": 5, "workspace_id": "work",
            "pull": "https://forge.example/team/repo/pulls/12",
            "forge": {"state": "found", "comment": 33},
            "carried": [1, 2, 4], "imported": [34], "resolved": true,
        },
    ]);
    serde_json::from_value(links).unwrap()
}
