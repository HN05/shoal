use shoal_ids::space_ids::SpaceId;
use shoal_protocol::runs::Tokens;
use tokio::sync::mpsc;

use crate::Agents;
use crate::queue::state::JobserverKnown;

pub(super) type Grants = mpsc::UnboundedReceiver<u32>;

pub(super) fn run_job(agents: &Agents, space: &SpaceId, known: JobserverKnown) -> Grants {
    let (sender, grants) = mpsc::unbounded_channel();
    (agents.agent_queue).run_job(space, known, move |tokens| {
        let _ = sender.send(tokens);
    });
    grants
}

/// A wrapper that reattached after a restart runs its job under the jobserver
/// it reports.
pub(super) fn report(
    agents: &Agents,
    space: &SpaceId,
    grants: &mut Option<Grants>,
    tokens: Tokens,
) {
    if grants.is_none() {
        *grants = Some(run_job(agents, space, JobserverKnown::OnceReported));
    }
    if agents.agent_queue.job_tokens(space, tokens) {
        agents.agent_queue.wake();
    }
}

pub(super) async fn next_grant(grants: &mut Option<Grants>) -> Option<u32> {
    match grants {
        Some(grants) => grants.recv().await,
        None => std::future::pending().await,
    }
}
