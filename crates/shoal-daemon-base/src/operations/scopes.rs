use std::sync::PoisonError;

use shoal_protocol::scope_tokens::ScopeToken;
use tokio::sync::watch;

use super::Operations;
use crate::callers::Caller;

pub(super) struct Scope {
    caller: Caller,
    requests: Option<watch::Receiver<()>>,
}

#[must_use]
pub struct WorkerRequest {
    _active: watch::Receiver<()>,
}

impl Operations {
    pub fn issue(&self, caller: &Caller) -> ScopeToken {
        self.grant(caller, None)
    }

    pub fn issue_tracked(&self, caller: &Caller) -> (ScopeToken, watch::Sender<()>) {
        let (drained, requests) = watch::channel(());
        (self.grant(caller, Some(requests)), drained)
    }

    fn grant(&self, caller: &Caller, requests: Option<watch::Receiver<()>>) -> ScopeToken {
        let token = ScopeToken::generate();
        let scope = Scope {
            caller: caller.clone(),
            requests,
        };
        let mut scopes = self.scopes.lock().unwrap_or_else(PoisonError::into_inner);
        scopes.insert(token.clone(), scope);
        token
    }

    pub fn revoke(&self, token: &ScopeToken) {
        let mut scopes = self.scopes.lock().unwrap_or_else(PoisonError::into_inner);
        scopes.remove(token);
    }

    pub fn caller(&self, token: &ScopeToken) -> Option<Caller> {
        let scopes = self.scopes.lock().unwrap_or_else(PoisonError::into_inner);
        scopes.get(token).map(|scope| scope.caller.clone())
    }

    pub fn worker_request(&self, token: &ScopeToken) -> Option<WorkerRequest> {
        let scopes = self.scopes.lock().unwrap_or_else(PoisonError::into_inner);
        Some(WorkerRequest {
            _active: scopes.get(token)?.requests.clone()?,
        })
    }
}
