use crate::{
    client::connection::{CommandPaths, Connector},
    model::ExecutionPlan,
};
use shoal_protocol::space_names::SpaceSelector;

/// A failure only warns: the agent starts, and `shoal acquire containers`
/// retries.
pub(super) async fn start_for_agent(paths: &CommandPaths, plan: &ExecutionPlan) {
    if plan.space.worktree.is_none() {
        return;
    }
    // As the agent, which the containers then end with.
    let agent = Connector {
        paths: (**paths).clone(),
        scope: Some(plan.scope_token.clone()),
    };
    let workspace = SpaceSelector::id(&plan.space.id);
    let started = crate::client::leases::start_agent_containers(&agent, workspace).await;
    if let Err(error) = started {
        eprintln!(
            "warning: the workspace's containers did not start: {error:#}; \
             `shoal acquire containers` retries"
        );
    }
}
