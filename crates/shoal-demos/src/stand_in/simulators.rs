//! A simulator that stays busy until a test grants it, counting each
//! request for it.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::allocation::Allocation;
use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::sim::{SimRequest, Simulator};

use super::Recorded;
use crate::daemon::Simulators;

impl Simulators for Recorded {
    fn lease_simulator<'a>(
        &'a self,
        workspace: &'a SpaceId,
        request: SimRequest,
        _: Option<&'a Caller>,
    ) -> BoxFuture<'a, Result<Allocation<Box<Simulator>>>> {
        *self.0.simulator_requests.lock().unwrap() += 1;
        let granted = *self.0.simulator_granted.lock().unwrap();
        self.0.acted.notify_waiters();
        let leased = match granted {
            true => Allocation::Granted(Box::new(simulator(workspace, &request.name))),
            false => Allocation::Busy("every simulator is leased".into()),
        };
        Box::pin(async { Ok(leased) })
    }
}

/// The device `UDID-1`, leased to `workspace` as `name`.
fn simulator(workspace: &SpaceId, name: &str) -> Simulator {
    serde_json::from_value(serde_json::json!({
        "id": "sim-1", "udid": "UDID-1", "device": "iPhone", "runtime": "iOS",
        "workspace_id": workspace, "last_workspace_id": workspace, "lease_name": name,
        "reason": null, "state": "leased", "last_used": 1, "error": null,
        "acquirer": {"kind": "user"},
    }))
    .unwrap()
}
