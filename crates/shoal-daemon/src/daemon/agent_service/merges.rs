//! The merges an execution runs.
use crate::daemon::Manager;
use crate::daemon::scope::Caller;
use crate::model::MergeOptions;
use crate::model::MergePlan;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Merges;
use shoal_agents::execution_connection::RecordChange;
use shoal_protocol::space_names::SpaceSelector;

impl Merges for Manager {
    fn prepare_merge<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        options: &'a MergeOptions,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<MergePlan>> {
        Box::pin(self.spaces.prepare_merge(self, selector, options, caller))
    }

    fn authorize_merge<'a>(
        &'a self,
        plan: &'a MergePlan,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.authorize_merge(self, plan, caller))
    }

    fn update_merge_records<'a>(&'a self, change: &'a RecordChange) -> BoxFuture<'a, ()> {
        Box::pin(self.spaces.update_merge_records(change))
    }

    fn record_merge_plan<'a>(
        &'a self,
        worker: &'a str,
        plan: &'a MergePlan,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.record_merge_plan(worker, plan))
    }
}
