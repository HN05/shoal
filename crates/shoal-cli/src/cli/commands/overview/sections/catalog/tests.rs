use serde_json::json;

use super::*;

/// The lines of `catalog` for space 3, as the daemon would answer it.
fn shown(catalog: serde_json::Value) -> Vec<String> {
    let catalog = serde_json::from_value(catalog).unwrap();
    let space = Selector::parse("s3").unwrap();
    lines(&catalog, Some(space), Palette::stdout(true))
}

#[test]
fn a_port_starts_with_the_path_that_acquires_it() {
    let lines = shown(json!({"ports": {
        "start": 49152, "end": 65535, "on_conflict": "suggest",
        "configured": {
            "db": {},
            "web": {"port": 3000, "env": "PORT", "requires_approval": true, "reason": "Preview"},
        },
    }}));
    assert_eq!(
        lines,
        [
            "s3/ports/db   automatic",
            "s3/ports/web  3000  PORT  needs approval (lease)  (Preview)",
            "automatic ports: 49152-65535, conflicts: suggest",
        ]
    );
}

#[test]
fn a_pool_says_how_much_of_it_is_available() {
    let used = |name: &str, readers: u32, used: u32| {
        json!({"kind": "rwlock", "readers": readers, "writers": 0, "read_available": true,
            "write_available": used == 0, "name": name, "capacity": 1, "used": used,
            "available": 1 - used})
    };
    let lines = shown(json!({"resources": [{
        "name": "devices", "scope": "global", "capacity": 2, "reason": null,
        "resources": {"alpha": {"kind": "rwlock"}, "beta": {"kind": "rwlock"}},
        "usage": {"name": "devices", "scope": "global", "capacity": 2, "used": 1, "available": 1,
            "configuration_matches": true, "resources": [used("alpha", 1, 1), used("beta", 0, 0)]},
    }]}));
    assert_eq!(
        lines,
        [
            "s3/resources/devices  1 of 2 available  global",
            "  --member alpha  rwlock  0 of 1 available, 1 readers, 0 writers",
            "  --member beta  rwlock  1 of 1 available",
        ]
    );
}

#[test]
fn a_secret_says_where_it_goes_and_never_what_it_is() {
    let lines = shown(json!({"secrets": [
        {"name": "token", "tools": ["gh"], "requires_approval": true, "approval_lifetime": "lease"},
        {"name": "key", "tools": [], "requires_approval": false, "approval_lifetime": "lease"},
    ]}));
    assert_eq!(
        lines,
        [
            "s3/secrets/token  tools: gh  needs approval (lease)",
            "s3/secrets/key    agent environment",
        ]
    );
}
