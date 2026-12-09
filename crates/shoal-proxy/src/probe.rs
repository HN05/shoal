//! Sending a kept request again, outside any agent's conversation, to learn
//! whether the limit that refused it still stands.
use std::{sync::Arc, time::Duration};

use crate::{
    Upstream,
    clock::{self, Clock},
    forward::{Attempt, Forwarder},
    request::{Buffered, StoredRequest},
    retry::{self, Failure},
};

/// How long a probe may take to read its answer's status and first event.
const PROBE_LIMIT: Duration = Duration::from_secs(2 * 60);

/// What the upstream did with a probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probed {
    /// It answered, so no limit refuses the request.
    Answered,
    /// A limit refused it, standing for `wait` when the upstream named
    /// when, with `retry_after` as its `Retry-After` alone asked.
    Limited {
        failure: Failure,
        wait: Option<Duration>,
        retry_after: Option<Duration>,
    },
    /// It failed for another reason, which says nothing of the limit.
    Failed(Failure),
}

/// Send `request` to `upstream`, with the upstream's key, and read only
/// the response's status and its stream's first event before dropping it.
pub async fn probe(upstream: &Upstream, request: &StoredRequest) -> Probed {
    probe_with(upstream, request, Arc::new(clock::Tokio::new())).await
}

pub(crate) async fn probe_with(
    upstream: &Upstream,
    request: &StoredRequest,
    clock: Arc<dyn Clock>,
) -> Probed {
    let Ok(request) = Buffered::stored(request) else {
        return Probed::Failed(Failure::Other);
    };
    // Nothing listens to its events: a probe reports only its outcome.
    let (events, _) = tokio::sync::mpsc::unbounded_channel();
    let forwarder = Forwarder::new(upstream.clone(), None, events, retry::POLICY, clock.clone());
    tokio::select! {
        attempt = forwarder.send(&request) => outcome(attempt),
        () = clock.deadline(PROBE_LIMIT) => Probed::Failed(Failure::Unreachable),
    }
}

/// The probe's outcome from its one `attempt`, whose answer, if any, is
/// dropped unread.
fn outcome(attempt: Attempt) -> Probed {
    match attempt {
        Attempt::Answered(_) => Probed::Answered,
        Attempt::Failed(failed) if failed.failure.limits() => Probed::Limited {
            failure: failed.failure,
            wait: failed.wait,
            retry_after: failed.retry_after,
        },
        Attempt::Failed(failed) => Probed::Failed(failed.failure),
    }
}

#[cfg(test)]
mod tests;
