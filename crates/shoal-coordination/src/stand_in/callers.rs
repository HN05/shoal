use futures_util::future::BoxFuture;
use shoal_protocol::scope_tokens::ScopeToken;

use crate::{daemon::Callers, scope::Caller};

pub(crate) struct Unconnected;

impl Callers for Unconnected {
    fn execution_caller<'a>(&'a self, _: &'a ScopeToken) -> BoxFuture<'a, Option<Caller>> {
        Box::pin(async { None })
    }
}
