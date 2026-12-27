//! What the agents' service needs of the rest of the daemon, which the
//! daemon implements here, in one module per interface.
use std::sync::Arc;

use shoal_agents::daemon::{
    Alerts, Approvals, Attestations, Chats, Checkpoints, Completions, Conversions, Daemon, Demos,
    Elsewhere, Handovers, Hooks, JobAdmission, JobStops, Jobs, Leases, Lifecycles, Links, Memory,
    Merges, Openings, Permissions, Pool, Preparations, Processes, Ranking, Repositories, Runners,
    Scope, Settings, Skills, Spaces, Terminals, Turns, Viewers,
};

use crate::daemon::Manager;

mod alert_records;
mod alerts;
mod approval_records;
mod approvals;
mod attestations;
mod chats;
mod checkpoints;
mod completion_records;
mod completions;
mod conversions;
mod demo_records;
mod demos;
mod edit_records;
mod elsewhere;
mod handovers;
mod hooks;
mod job_admission;
mod job_records;
mod job_stops;
mod jobs;
mod lease_records;
mod leases;
mod lifecycles;
mod link_records;
mod links;
mod memory;
mod merges;
mod openings;
mod permissions;
mod pool;
mod preparations;
mod processes;
mod ranking;
mod records;
mod removals;
mod repositories;
mod review_records;
mod runners;
mod scope;
mod scope_records;
mod settings;
mod setup_records;
mod skills;
mod space_records;
mod spaces;
mod terminals;
mod thread_records;
mod turns;
mod usage_records;
mod viewers;

pub(crate) use alert_records::AgentAlerts;
pub(crate) use completion_records::AgentCompletions;
pub(crate) use records::AgentRecords;
pub(crate) use removals::SpaceRemovals;

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn chats(&self) -> &dyn Chats {
        self
    }

    fn completions(&self) -> &dyn Completions {
        self
    }

    fn processes(&self) -> &dyn Processes {
        self
    }

    fn hooks(&self) -> &dyn Hooks {
        self
    }

    fn checkpoints(&self) -> &dyn Checkpoints {
        self
    }

    fn lifecycles(&self) -> &dyn Lifecycles {
        self
    }

    fn openings(&self) -> &dyn Openings {
        self
    }

    fn conversions(&self) -> &dyn Conversions {
        self
    }

    fn merges(&self) -> &dyn Merges {
        self
    }

    fn turns(&self) -> &dyn Turns {
        self
    }

    fn usage(&self) -> &dyn shoal_agents::daemon::Usage {
        self
    }

    fn repositories(&self) -> &dyn Repositories {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn alerts(&self) -> &dyn Alerts {
        self
    }

    fn approvals(&self) -> &dyn Approvals {
        self
    }

    fn scope(&self) -> &dyn Scope {
        self
    }

    fn permissions(&self) -> &dyn Permissions {
        self
    }

    fn demos(&self) -> &dyn Demos {
        self
    }

    fn viewers(&self) -> &dyn Viewers {
        self
    }

    fn terminals(&self) -> &dyn Terminals {
        self
    }

    fn links(&self) -> &dyn Links {
        self
    }

    fn jobs(&self) -> &dyn Jobs {
        self
    }

    fn job_admission(&self) -> &dyn JobAdmission {
        self
    }

    fn job_stops(&self) -> &dyn JobStops {
        self
    }

    fn leases(&self) -> &dyn Leases {
        self
    }

    fn memory(&self) -> &dyn Memory {
        self
    }

    fn handovers(&self) -> &dyn Handovers {
        self
    }

    fn elsewhere(&self) -> &dyn Elsewhere {
        self
    }

    fn ranking(&self) -> &dyn Ranking {
        self
    }

    fn pool(&self) -> &dyn Pool {
        self
    }

    fn skills(&self) -> &dyn Skills {
        self
    }

    fn attestations(&self) -> &dyn Attestations {
        self
    }

    fn runners(&self) -> &dyn Runners {
        self
    }

    fn preparations(self: Arc<Self>) -> Arc<dyn Preparations> {
        self
    }
}

#[cfg(test)]
pub(crate) mod tests;
