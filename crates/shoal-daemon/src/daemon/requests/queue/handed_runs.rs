//! The connection of a client that follows a run it handed to a runner.
use std::sync::Arc;

use anyhow::Result;
use shoal_ids::run_ids::RunId;
use tokio::net::UnixStream;

use crate::daemon::{
    Manager,
    answer::{self, OperationGuard},
};
use crate::protocol::{self, Body, Response};

/// Answer with how `run` ended once it does, unless the client hangs up
/// first, which leaves the agents' service to cancel the run.
pub(super) async fn follow(
    mut stream: UnixStream,
    request_id: u64,
    manager: Arc<Manager>,
    run: RunId,
    guard: OperationGuard,
) -> Result<()> {
    // A follow lasts as long as its run, which no daemon update waits for.
    drop(guard);
    let followed = manager
        .agents
        .follow_run(&run, answer::hangup(&mut stream))
        .await;
    let body = match followed {
        Ok(Some(result)) => Body::RunResult(result),
        Ok(None) => return Ok(()),
        Err(error) => answer::failure(&error),
    };
    protocol::write(&mut stream, &Response::new(request_id, body)).await
}
