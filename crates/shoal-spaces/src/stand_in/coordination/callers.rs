use futures_util::future::BoxFuture;
use shoal_protocol::scope_tokens::ScopeToken;

use crate::scope::Caller;

pub(crate) struct Unconnected;

impl shoal_coordination::daemon::Callers for Unconnected {
    fn execution_caller<'a>(&'a self, _: &'a ScopeToken) -> BoxFuture<'a, Option<Caller>> {
        Box::pin(async { None })
    }
}
