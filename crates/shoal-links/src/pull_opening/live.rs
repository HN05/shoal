use std::sync::OnceLock;

use shoal_daemon_base::claims::ClaimId;
use shoal_protocol::{links::OpenOutcome, protocol::Body};

pub(crate) type Active = crate::operations::active::Active<Live>;

/// What the daemon keeps of a PR opening while a worker of this run
/// carries it out.
pub(crate) struct Live {
    pub claim: ClaimId,
    /// What the daemon answered the worker's request to open the PR.
    pub opened: OnceLock<OpenOutcome>,
}

impl Live {
    pub(super) fn of(claim: ClaimId) -> Self {
        Self {
            claim,
            opened: OnceLock::new(),
        }
    }

    pub(super) fn answered(&self, body: &Body) {
        if let Body::Opened(outcome) = body {
            self.opened.get_or_init(|| outcome.clone());
        }
    }
}
