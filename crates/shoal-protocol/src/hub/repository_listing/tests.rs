use serde_json::json;

use super::*;

/// An entry's JSON is this machine's registration's, so one only other
/// machines register must not read back as one of this machine's.
#[test]
fn an_entry_keeps_whether_this_machine_registers_it_across_the_wire() {
    let entries: Vec<RepositoryEntry> = serde_json::from_value(json!([
        {
            "id": "web-here", "number": 1, "path": "/web", "source": "/web", "last_used": 0,
            "workspaces_dir": "/shoal/web",
            "elsewhere": [{"machine": "desk", "machine_id": "m-desk", "id": "web-desk", "number": 1, "name": "web"}],
        },
        {"elsewhere": [{"machine": "desk", "machine_id": "m-desk", "id": "api-desk", "number": 2, "name": "api"}]},
    ]))
    .unwrap();
    let wire = crate::encoding::encode(&entries).unwrap();
    let read: Vec<RepositoryEntry> = crate::encoding::decode(&wire).unwrap();
    let shown: Vec<(Option<String>, Vec<String>)> = (read.iter())
        .map(|entry| {
            let here = entry.here.as_ref().map(|here| here.id.to_string());
            let elsewhere = entry
                .elsewhere
                .iter()
                .map(|other| other.registered.id.to_string());
            (here, elsewhere.collect())
        })
        .collect();
    assert_eq!(
        shown,
        [
            (Some("web-here".to_owned()), vec!["web-desk".to_owned()]),
            (None, vec!["api-desk".to_owned()]),
        ]
    );
}
