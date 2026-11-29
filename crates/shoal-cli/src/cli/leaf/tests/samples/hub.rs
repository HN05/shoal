//! What `shoal hub` prints: a membership, its end, the hub's members, a
//! pairing code, a revoked member and an update of the hub.
use anyhow::Result;
use serde_json::json;

use crate::cli::leaf::tests::decoded;
use crate::client::output::hub::Paired;
use shoal_protocol::hub::{HubUpdate, Left, Membership, Overview, Revoked};

pub(in crate::cli::leaf::tests) fn memberships() -> Result<Vec<Membership>> {
    decoded(vec![
        json!({
            "joined_at": 1795900000,
            "number": 1,
            "member": "member 0",
            "name": "fix-login",
            "through": {"url": "https://git.example.com/owner/repo/pulls/14"},
        }),
        json!({
            "joined_at": 1795900060,
            "number": 2,
            "member": "member 1",
            "name": "laptop",
            "through": {"command": ["command 1"]},
        }),
    ])
}

pub(in crate::cli::leaf::tests) fn left() -> Result<Vec<Left>> {
    decoded(vec![
        json!({
            "membership": {
                "joined_at": 1795900000,
                "number": 3,
                "member": "member 0",
                "name": "fix-login",
                "through": {"url": "https://git.example.com/owner/repo/pulls/14"},
            },
            "revoked": true,
        }),
        json!({
            "membership": {
                "joined_at": 1795900060,
                "number": 4,
                "member": "member 1",
                "name": "laptop",
                "through": {"command": ["command 1"]},
            },
            "revoked": false,
        }),
    ])
}

pub(in crate::cli::leaf::tests) fn overviews() -> Result<Vec<Overview>> {
    decoded(vec![
        json!({
            "listener": {
                "address": "192.0.2.4:7700",
                "error": "error 0",
                "url": "https://git.example.com/owner/repo/pulls/14",
            },
            "members": [
                {
                    "availability": {"availability": "always_on", "reason": "set"},
                    "capacity": {
                        "agents": ["agents 0"],
                        "away": true,
                        "heavy_free": 3,
                        "heavy_waiting": 3,
                        "light_free": true,
                        "max_heavy_agents": 3,
                        "memory_free": 3,
                        "paused": 3,
                        "repositories": [
                            {
                                "agents": ["agents 0"],
                                "demand": {"busy_seconds": 3, "heavy_waiting": 3},
                                "origin": "git.example.com/owner/repo",
                            },
                            {"origin": "git.example.com/owner/repo"},
                        ],
                    },
                    "connected": true,
                    "exclusive": {
                        "busy_seconds": 3,
                        "heavy_waiting": 3,
                        "repositories": ["repositories 0"],
                    },
                    "hub": true,
                    "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f96",
                    "joined_at": 1795900000,
                    "number": 5,
                    "kind": "machine",
                    "last_seen": 1795900000,
                    "name": "fix-login",
                    "speeds": {"key0": 3},
                    "version": "0.22.0",
                },
                {
                    "connected": false,
                    "hub": false,
                    "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f97",
                    "joined_at": 1795900060,
                    "number": 6,
                    "kind": "device",
                    "last_seen": 1795900060,
                    "name": "laptop",
                    "version": "0.22.1",
                },
                {
                    "availability": {
                        "availability": "intermittent",
                        "percent": 5,
                        "reason": "connected",
                    },
                    "capacity": {"heavy_free": 5, "heavy_waiting": 5, "light_free": true},
                    "connected": true,
                    "exclusive": {
                        "busy_seconds": 5,
                        "heavy_waiting": 5,
                        "repositories": ["repositories 2"],
                    },
                    "hub": true,
                    "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f98",
                    "joined_at": 1795900120,
                    "number": 7,
                    "kind": "machine",
                    "last_seen": 1795900120,
                    "name": "Plan",
                    "unreported": {"failed": "measure", "error": "cannot read memory: no such file"},
                    "speeds": {"key2": 5},
                    "version": "0.22.2",
                },
                {
                    "availability": {
                        "availability": "intermittent",
                        "battery": false,
                        "reason": "new",
                    },
                    "connected": false,
                    "hub": false,
                    "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f99",
                    "joined_at": 1795900180,
                    "number": 8,
                    "kind": "device",
                    "last_seen": 1795900180,
                    "name": "fix-login",
                    "version": "0.22.3",
                },
            ],
        }),
        json!({
            "listener": {
                "address": "192.0.2.5:7700",
                "url": "https://git.example.com/owner/repo/pulls/15",
            },
            "members": [
                {
                    "connected": false,
                    "hub": false,
                    "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f97",
                    "joined_at": 1795900060,
                    "number": 9,
                    "kind": "device",
                    "last_seen": 1795900060,
                    "name": "laptop",
                    "version": "0.22.1",
                },
            ],
            "revoked": [
                {
                    "connected": false,
                    "hub": false,
                    "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9a",
                    "joined_at": 1795900240,
                    "number": 20,
                    "kind": "machine",
                    "last_seen": 1795900240,
                    "name": "old-laptop",
                    "unreported": {"failed": "report", "error": "cannot read memory: no such file"},
                    "revoked_at": 1795900300,
                    "version": "0.21.0",
                },
                {
                    "availability": {"availability": "always_on", "reason": "set"},
                    "capacity": {"heavy_free": 1, "heavy_waiting": 0, "light_free": true},
                    "connected": false,
                    "exclusive": {
                        "busy_seconds": 7,
                        "heavy_waiting": 1,
                        "repositories": ["repositories 3"],
                    },
                    "hub": false,
                    "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f9b",
                    "joined_at": 1795900250,
                    "number": 21,
                    "kind": "machine",
                    "last_seen": 1795900250,
                    "name": "old-desktop",
                    "revoked_at": 1795900310,
                    "speeds": {"key3": 7},
                    "version": "0.21.1",
                },
            ],
        }),
    ])
}

pub(in crate::cli::leaf::tests) fn paired() -> Result<Vec<Paired>> {
    decoded(vec![
        json!({
            "code": "https://hub.example.com/pair#code=Ab12&key=BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc",
            "expires_at": 1795900000,
            "installer": "curl -fsSL https://hub.example.com/install | sh -s -- 'https://hub.example.com/pair#code=Ab12'",
            "join": "shoal hub join 'https://hub.example.com/pair#code=Ab12'",
            "warnings": ["http://desk.tailnet.ts.net:7474 is http:// to another machine"],
        }),
        json!({
            "code": "https://desk.tailnet.ts.net:7474/pair#code=Cd34&key=BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc",
            "expires_at": 1795900060,
            "installer": "installer 1",
            "join": "join 1",
        }),
    ])
}

pub(in crate::cli::leaf::tests) fn revoked() -> Result<Vec<Revoked>> {
    decoded(vec![
        json!({
            "fetched": [
                {
                    "last_at": 1795900000,
                    "machine": "fix-login",
                    "setting": "setting 0",
                },
            ],
            "member": {
                "availability": {"availability": "always_on", "reason": "set"},
                "capacity": {
                    "agents": ["agents 0"],
                    "away": true,
                    "heavy_free": 3,
                    "heavy_waiting": 3,
                    "light_free": true,
                    "max_heavy_agents": 3,
                    "memory_free": 3,
                    "paused": 3,
                    "repositories": [
                        {
                            "agents": ["agents 0"],
                            "demand": {"busy_seconds": 3, "heavy_waiting": 3},
                            "origin": "git.example.com/owner/repo",
                        },
                        {"origin": "git.example.com/owner/repo"},
                    ],
                },
                "connected": true,
                "exclusive": {
                    "busy_seconds": 3,
                    "heavy_waiting": 3,
                    "repositories": ["repositories 0"],
                },
                "hub": true,
                "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f96",
                "joined_at": 1795900000,
                "number": 10,
                "kind": "machine",
                "last_seen": 1795900000,
                "name": "fix-login",
                "speeds": {"key0": 3},
                "version": "0.22.0",
            },
        }),
        json!({
            "member": {
                "connected": false,
                "hub": false,
                "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f97",
                "joined_at": 1795900060,
                "number": 11,
                "kind": "device",
                "last_seen": 1795900060,
                "name": "laptop",
                "version": "0.22.1",
            },
        }),
        json!({
            "fetched": [
                {
                    "last_at": 1795900120,
                    "machine": "Plan",
                    "setting": "setting 2",
                },
            ],
            "member": {
                "availability": {
                    "availability": "intermittent",
                    "percent": 5,
                    "reason": "connected",
                },
                "capacity": {"heavy_free": 5, "heavy_waiting": 5, "light_free": true},
                "connected": true,
                "exclusive": {
                    "busy_seconds": 5,
                    "heavy_waiting": 5,
                    "repositories": ["repositories 2"],
                },
                "hub": true,
                "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f98",
                "joined_at": 1795900120,
                "number": 12,
                "kind": "machine",
                "last_seen": 1795900120,
                "name": "Plan",
                "unreported": {"failed": "measure", "error": "cannot read memory: no such file"},
                "speeds": {"key2": 5},
                "version": "0.22.2",
            },
        }),
        json!({
            "member": {
                "availability": {
                    "availability": "intermittent",
                    "battery": false,
                    "reason": "new",
                },
                "connected": false,
                "hub": false,
                "id": "8399cf16-eaf4-4b70-8fa5-d29d48557f99",
                "joined_at": 1795900180,
                "number": 13,
                "kind": "device",
                "last_seen": 1795900180,
                "name": "fix-login",
                "unreported": {"failed": "report", "error": "cannot read memory: no such file"},
                "version": "0.22.3",
            },
        }),
    ])
}

pub(in crate::cli::leaf::tests) fn updates() -> Result<Vec<HubUpdate>> {
    decoded(vec![
        json!({"installed": "0.22.0", "previous": "0.22.0", "restarts": true}),
        json!({"previous": "0.22.1", "restarts": false}),
    ])
}
