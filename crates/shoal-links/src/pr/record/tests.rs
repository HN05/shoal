use super::StoredRegistration;

/// Registrations as records keep them, which take every part of their
/// shape.
pub(super) fn registrations() -> Vec<StoredRegistration> {
    let head = "0123456789abcdef0123456789abcdef01234567";
    let registrations = serde_json::json!([
        {
            "space_id": "space-0",
            "urls": ["https://forge.example/team/repo/pulls/12"], "merged_head": head,
            "head": null, "error": "the forge could not be reached",
        },
        {
            "space_id": "space-1",
            "urls": ["https://forge.example/team/repo/pulls/13"], "head": null, "error": null,
        },
        {"space_id": "space-2", "head": head, "error": null},
    ]);
    serde_json::from_value(registrations).unwrap()
}
