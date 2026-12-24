//! The spaces demos run in, the executions that run them, their stops and
//! the ports their viewers serve on.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_demos::daemon::{
    Alerts, Daemon, Executions, Hosts, Joining, Ports, Proof, Reserved, Settings, Simulators,
    Spaces, Stops,
};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_leases::{allocation::Allocation, ports::Acquisition};
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    daemon::{
        Manager,
        executions::{Save, StopPolicy, StopRequest},
    },
    model::{Execution, PortRequest, Space},
    process::{execution::Processes, identity::Scan},
};

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn executions(&self) -> &dyn Executions {
        self
    }

    fn stops(&self) -> &dyn Stops {
        self
    }

    fn ports(&self) -> &dyn Ports {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn simulators(&self) -> &dyn Simulators {
        self
    }

    fn alerts(&self) -> &dyn Alerts {
        self
    }

    fn hosts(&self) -> &dyn Hosts {
        self
    }
}

impl Spaces for Manager {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space(selector))
    }

    fn select_space_id<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<SpaceId>> {
        Box::pin(self.spaces.select_space_id(selector))
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        Box::pin(self.spaces.find_space(id))
    }
}

impl Executions for Manager {
    fn execution<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<Option<Execution>>> {
        Box::pin(self.agents.execution(id))
    }

    fn scope_token<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<ScopeToken>> {
        Box::pin(self.agents.execution_scope_token(id))
    }

    fn joining<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Joining>> {
        Box::pin(async move {
            let home = self.agents.execution_home(self, id).await?;
            let (home, configured, ports) = self.agents.joining_environment(home).await?;
            Ok(Joining {
                space: home.plan_space(),
                configured,
                ports,
            })
        })
    }
}

impl Stops for Manager {
    fn ask_to_stop(
        &self,
        executions: Vec<ExecutionId>,
        cause: EndCause,
    ) -> BoxFuture<'_, Vec<ExecutionId>> {
        Box::pin(async move {
            let request = StopRequest::requested(cause, Save::Nothing);
            // Native scans run after the connection map is released, as a
            // workspace stop runs them.
            let connections = self.agents.executions().connections().await;
            let mut disconnected = Vec::new();
            for id in executions {
                if connections.is_connected(&id) {
                    let _ = (self.agents)
                        .request_stop(self, &connections, &id, &request)
                        .await;
                } else {
                    disconnected.push(id);
                }
            }
            disconnected
        })
    }

    fn stop_disconnected<'a>(
        &'a self,
        execution: &'a Execution,
        proof: Proof,
    ) -> BoxFuture<'a, Result<()>> {
        let policy = match proof {
            Proof::Complete => StopPolicy::RequireCompleteProof,
            Proof::ForRemoval => StopPolicy::ForRemoval,
        };
        Box::pin(self.agents.stop_disconnected(self, execution, policy))
    }

    fn inspect_execution<'a>(
        &'a self,
        execution: &'a Execution,
        scan: &'a Scan,
    ) -> BoxFuture<'a, Result<Processes>> {
        Box::pin(self.agents.inspect_execution(self, execution, scan))
    }

    fn forget_execution<'a>(&'a self, execution: &'a ExecutionId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.forget_execution(self, execution))
    }
}

impl Ports for Manager {
    fn reserve_port<'a>(
        &'a self,
        workspace: &'a SpaceId,
        name: String,
        request: PortRequest,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Reserved>> {
        Box::pin(async move {
            let workspace = SpaceSelector::id(workspace);
            let acquired = (self.leases)
                .acquire_port(self, &workspace, name, request, caller)
                .await?;
            Ok(match acquired {
                Acquisition::Allocation(Allocation::Granted(reservation)) => {
                    Reserved::Port(reservation.port)
                }
                Acquisition::Allocation(Allocation::Busy(message)) => Reserved::Busy(message),
                Acquisition::Allocation(Allocation::Approval(request)) => {
                    Reserved::Approval(request)
                }
                Acquisition::Suggested(_) => Reserved::Unreserved,
            })
        })
    }
}
