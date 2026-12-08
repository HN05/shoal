//! The approval requests the service records, which a test decides.
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Result, ensure};
use shoal_daemon_base::approval_requests::ReasonRequired;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::{ApprovalRequest, DecisionStatus, Specification, Target};
use shoal_store::{Read, Write};

use crate::daemon::ApprovalRecords;

/// Approval requests by owner, target and name, each bound to its settings
/// as the daemon's are, which a test decides.
#[derive(Default)]
pub(crate) struct Requests {
    requests: Mutex<HashMap<(SpaceId, Target, String), ApprovalRequest>>,
    /// How many requests it recorded, which numbers their keys.
    made: AtomicUsize,
}

impl Requests {
    /// Decide the request for `name` of `target`.
    pub(crate) fn decide(&self, target: &Target, name: &str, status: DecisionStatus) {
        let mut requests = self.requests.lock().unwrap();
        let key = (SpaceId::from("workspace"), target.clone(), name.to_owned());
        requests.get_mut(&key).expect("a request").status = status;
    }

    /// Have the request for `name` of `target` hold `specification`, which
    /// its target never makes, as a record changed outside the daemon would.
    pub(crate) fn respecify(&self, target: &Target, name: &str, specification: Specification) {
        let mut requests = self.requests.lock().unwrap();
        let key = (SpaceId::from("workspace"), target.clone(), name.to_owned());
        requests.get_mut(&key).expect("a request").specification = specification;
    }
}

impl ApprovalRecords for Requests {
    fn check_approval(
        &self,
        _tx: &Write<'_>,
        request: ApprovalRequest,
    ) -> Result<Option<ApprovalRequest>> {
        let mut requests = self.requests.lock().unwrap();
        let key = (
            request.space_id.clone(),
            request.target.clone(),
            request.name.clone(),
        );
        if !requests.contains_key(&key) {
            ensure!(!request.reason.is_empty(), ReasonRequired);
        }
        let specification = request.specification.clone();
        let stored = requests.entry(key).or_insert_with(|| ApprovalRequest {
            key: format!("request-{}", self.made.fetch_add(1, Ordering::Relaxed)),
            ..request
        });
        ensure!(
            stored.specification == specification,
            "approval request settings changed"
        );
        Ok((stored.status != DecisionStatus::Approved).then(|| stored.clone()))
    }

    fn release_approval(
        &self,
        _tx: &Write<'_>,
        owner: &SpaceId,
        target: &Target,
        name: &str,
    ) -> Result<bool> {
        let key = (owner.clone(), target.clone(), name.to_owned());
        Ok(self.requests.lock().unwrap().remove(&key).is_some())
    }

    fn current_approval(
        &self,
        _read: &Read<'_>,
        owner: &SpaceId,
        target: &Target,
        name: &str,
    ) -> Result<Option<ApprovalRequest>> {
        let key = (owner.clone(), target.clone(), name.to_owned());
        Ok(self.requests.lock().unwrap().get(&key).cloned())
    }
}
