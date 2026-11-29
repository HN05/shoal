//! What every command prints the same way in place of its output: an
//! approval it waits for or was denied, and a request the hub holds for an
//! offline machine. The busy refusals take the rest of what a request that
//! acquired nothing prints.
use anyhow::Result;
use serde_json::{Value, json};
use shoal_protocol::{approvals::DecisionStatus, hub::routing::Queued};

use super::{OTHER_SPACE, with};
use crate::{cli::leaf::tests::decoded, client::output::acquisition::NotAcquired};

/// Each kind of request, waiting or denied, and each busy refusal.
pub(in crate::cli::leaf::tests) fn approvals() -> Result<Vec<NotAcquired>> {
    let mut samples = Vec::new();
    for request in super::approvals::requests()? {
        let code = match request.status {
            DecisionStatus::Denied => "approval_denied",
            _ => "approval_pending",
        };
        samples.push(refused(code, json!({"request": request})));
    }
    samples.extend([
        refused(
            "resource_busy",
            json!({"message": "devices is busy", "pool": "devices", "resource": "iphone"}),
        ),
        refused(
            "simulator_busy",
            json!({"message": "every simulator is taken"}),
        ),
        json!({"acquired": false}),
    ]);
    decoded(samples)
}

fn refused(code: &str, fields: Value) -> Value {
    with(json!({"acquired": false, "code": code}), fields)
}

pub(in crate::cli::leaf::tests) fn held() -> Result<Vec<Queued>> {
    decoded(vec![
        json!({
            "machine": OTHER_SPACE,
            "name": "desk",
            "last_seen": 1795899000,
            "expires_at": 1795986400,
        }),
        json!({"machine": OTHER_SPACE, "name": "desk", "last_seen": null, "expires_at": 1795986400}),
    ])
}
