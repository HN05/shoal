use std::time::Duration;

use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{agent::Agent, model::Contribution, protocol::RepositoryMethod};
use tokio::io::AsyncReadExt as _;

use crate::connection::{Daemon, Stream, open};

const HOLD_RETRY: Duration = Duration::from_secs(1);

/// Register a fork of `source` to contribute to, or the repository already
/// registered for it, which cleanup keeps while the hold lives. `agent`'s
/// programs must be on `search_path`, the caller's.
pub async fn register_contribution(
    daemon: &(impl Daemon + Clone + Send + 'static),
    source: String,
    agent: Option<Agent>,
    search_path: &std::ffi::OsStr,
) -> Result<(Contribution, ContributionHold)> {
    let method = RepositoryMethod::RegisterContribution {
        source,
        name: None,
        agent,
        search_path: search_path.to_string_lossy().into_owned(),
    };
    let (stream, body) = open(daemon, method).await?;
    let contribution = Contribution::try_from(body.into_result()?)?;
    let repository = contribution.repository.id.clone();
    let hold = tokio::spawn(keep_contribution(daemon.clone(), repository, stream));
    Ok((contribution, ContributionHold(hold)))
}

/// Keeps a registered contribution from cleanup while it lives, from its
/// registration on. It holds it again after a daemon restart.
pub struct ContributionHold(tokio::task::JoinHandle<()>);

impl Drop for ContributionHold {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Hold `repository` on the registration's `stream`, and once the daemon
/// closes it, on a new connection, until the repository is gone.
async fn keep_contribution(daemon: impl Daemon, repository: RepositoryId, mut stream: Stream) {
    let mut closed = [0u8; 1];
    let _ = stream.read(&mut closed).await;
    loop {
        crate::clock::sleep(HOLD_RETRY).await;
        let repository = repository.clone();
        if let Ok((mut stream, body)) =
            open(&daemon, RepositoryMethod::HoldContribution { repository }).await
        {
            // A refusal means the repository is no longer registered.
            if body.into_result().is_err() {
                return;
            }
            let _ = stream.read(&mut closed).await;
        }
    }
}
