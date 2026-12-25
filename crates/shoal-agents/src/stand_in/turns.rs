use futures_util::future::BoxFuture;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::space_names::SpaceSelector;

use super::Recorded;
use crate::daemon::Turns;

impl Turns for Recorded {
    fn end_marked_turn<'a>(
        &'a self,
        _: &'a SpaceSelector,
        _: Option<&'a ExecutionId>,
        _: Option<String>,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}
