use std::sync::OnceLock;

use shoal_daemon_base::claims::ClaimId;
use shoal_protocol::{links::OpenOutcome, protocol::Body};

pub(crate) type Active = crate::operations::active::Active<Live>;

pub(crate) struct Live {
    pub claim: ClaimId,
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
