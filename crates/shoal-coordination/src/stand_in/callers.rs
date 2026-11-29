//! The executions scope tokens stand for, for the tests of other tokens.
use futures_util::future::BoxFuture;
use shoal_protocol::scope_tokens::ScopeToken;

use crate::{daemon::Callers, scope::Caller};

/// No execution's wrapper is connected, so no token stands for one.
pub(crate) struct Unconnected;

impl Callers for Unconnected {
    fn execution_caller<'a>(&'a self, _: &'a ScopeToken) -> BoxFuture<'a, Option<Caller>> {
        Box::pin(async { None })
    }
}
