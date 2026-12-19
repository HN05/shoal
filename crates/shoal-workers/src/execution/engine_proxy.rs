use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result};
use backon::ExponentialBuilder;
use shoal_engine_proxy::{Recorder, creates::Created};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    containers::JobContainerCreates, protocol::AgentMethod, space_names::SpaceSelector,
};
use tokio::{net::UnixListener, task::JoinHandle};

use crate::client::connection::{CommandPaths, is_unreachable, stream_closed};

/// The socket the wrapper serves the API on, and the runtime's socket it
/// forwards each request to.
#[derive(Debug, Clone)]
pub struct EngineProxy {
    pub socket: PathBuf,
    pub upstream: PathBuf,
}

/// The served API, which ends with the wrapper.
pub(super) struct Serving(JoinHandle<std::io::Result<()>>);

impl Drop for Serving {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Serve `proxy` for the CI job in `space`, recording its creates through
/// the daemon at `paths`.
pub(super) fn serve(paths: &CommandPaths, space: &SpaceId, proxy: EngineProxy) -> Result<Serving> {
    let listener = (UnixListener::bind(&proxy.socket))
        .with_context(|| format!("serve the container API at {}", proxy.socket.display()))?;
    let recorder = DaemonRecord {
        paths: paths.clone(),
        space: SpaceSelector::id(space),
    };
    let serving = shoal_engine_proxy::serve(listener, proxy.upstream, recorder);
    Ok(Serving(tokio::spawn(serving)))
}

struct DaemonRecord {
    paths: CommandPaths,
    space: SpaceSelector,
}

impl Recorder for DaemonRecord {
    async fn record(&self, created: Created) -> Result<()> {
        let created = JobContainerCreates {
            containers: created.containers,
            volumes: created.volumes,
            networks: created.networks,
        };
        let attempt = || async {
            let report = AgentMethod::ReportJobContainers {
                space: self.space.clone(),
                created: created.clone(),
            };
            match crate::wrapper_requests::send(&self.paths, report).await {
                Err(error) if no_daemon_answered(&error) => Err(error),
                sent => Ok(sent),
            }
        };
        shoal_retry::until_ok(retries(), attempt).await
    }
}

/// Whether `error` says no daemon answered, as while one restarts, so the
/// create waits for one; any other failure, such as a refusal, refuses
/// the create.
fn no_daemon_answered(error: &anyhow::Error) -> bool {
    is_unreachable(error) || stream_closed(error)
}

fn retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_millis(200))
        .with_max_delay(Duration::from_secs(5))
        .with_jitter()
}

#[cfg(test)]
mod tests;
