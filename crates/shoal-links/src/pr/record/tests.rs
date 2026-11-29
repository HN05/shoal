use super::StoredRegistration;

/// Registrations as rows keep them, which take every part of their shape.
pub(super) fn registrations() -> Vec<StoredRegistration> {
    let head = "0123456789abcdef0123456789abcdef01234567";
    let registrations = serde_json::json!([
        {
            "urls": ["https://forge.example/team/repo/pulls/12"], "merged_head": head,
            "head": null, "error": "the forge could not be reached",
        },
        {"urls": ["https://forge.example/team/repo/pulls/13"], "head": null, "error": null},
        {"head": head, "error": null},
    ]);
    serde_json::from_value(registrations).unwrap()
}
