use shoal_protocol::agent_ends::EndCause;
use std::collections::BTreeMap;
use std::ffi::OsString;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::config::Effective;
use shoal_core::process::{execution::Processes, identity::Scan};
use shoal_daemon_base::allocation::Allocation;
use shoal_daemon_base::callers::Caller;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_interface_derive::interface;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::demos::{Launch, Unplaced};
use shoal_protocol::model::{Execution, ExecutionSpace, PortRequest, PortReservation, Space};
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::sim::{SimRequest, Simulator};
use shoal_protocol::space_names::SpaceSelector;

pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn executions(&self) -> &dyn Executions;
    fn stops(&self) -> &dyn Stops;
    fn ports(&self) -> &dyn Ports;
    fn settings(&self) -> &dyn Settings;
    fn simulators(&self) -> &dyn Simulators;
    fn alerts(&self) -> &dyn Alerts;
    fn hosts(&self) -> &dyn Hosts;
}

#[interface]
pub trait Spaces: Send + Sync {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>>;

    fn select_space_id<'a>(&'a self, selector: &'a SpaceSelector)
    -> BoxFuture<'a, Result<SpaceId>>;

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>>;
}

#[interface]
pub trait Executions: Send + Sync {
    fn execution<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<Option<Execution>>>;

    fn scope_token<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Result<ScopeToken>>;

    fn joining<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Joining>>;
}

#[interface]
pub trait Stops: Send + Sync {
    /// Returns the executions whose wrappers are not connected.
    fn ask_to_stop(
        &self,
        executions: Vec<ExecutionId>,
        cause: EndCause,
    ) -> BoxFuture<'_, Vec<ExecutionId>>;

    fn stop_disconnected<'a>(
        &'a self,
        execution: &'a Execution,
        proof: Proof,
    ) -> BoxFuture<'a, Result<()>>;

    fn inspect_execution<'a>(
        &'a self,
        execution: &'a Execution,
        scan: &'a Scan,
    ) -> BoxFuture<'a, Result<Processes>>;

    fn forget_execution<'a>(&'a self, execution: &'a ExecutionId) -> BoxFuture<'a, Result<()>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    /// Its records stay unless it is proven fully stopped.
    Complete,
    /// Its verified processes stop, leaving its records.
    ForRemoval,
}

pub struct Joining {
    pub space: ExecutionSpace,
    pub configured: BTreeMap<String, OsString>,
    pub ports: Vec<PortReservation>,
}

#[interface]
pub trait Ports: Send + Sync {
    fn reserve_port<'a>(
        &'a self,
        workspace: &'a SpaceId,
        name: String,
        request: PortRequest,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Reserved>>;
}

pub enum Reserved {
    Port(u16),
    Busy(String),
    Approval(Box<ApprovalRequest>),
    Unreserved,
}

#[interface]
pub trait Settings: Send + Sync {
    fn space_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>>;
}

#[interface]
pub trait Simulators: Send + Sync {
    fn lease_simulator<'a>(
        &'a self,
        workspace: &'a SpaceId,
        request: SimRequest,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Allocation<Box<Simulator>>>>;
}

#[interface]
pub trait Alerts: Send + Sync {
    fn send_up<'a>(&'a self, caller: &'a Caller, message: String) -> BoxFuture<'a, Result<()>>;
}

#[interface]
pub trait Hosts: Send + Sync {
    fn place_demo(&self, placement: Placement) -> Result<()>;

    fn demo_screen<'a>(&'a self, launch: &'a Launch) -> BoxFuture<'a, Result<String>>;

    fn send_demo_keys<'a>(&'a self, launch: &'a Launch, keys: &'a str)
    -> BoxFuture<'a, Result<()>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub workspace: SpaceId,
    pub demo: Unplaced,
    pub command: Vec<String>,
    pub env: BTreeMap<String, String>,
}
