use anyhow::Result;
use serde_json::{Value, json};
use shoal_protocol::{approvals::DecisionStatus, hub::routing::Queued};

use super::{OTHER_SPACE, with};
use crate::{cli::leaf::tests::decoded, client::output::acquisition::NotAcquired};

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
