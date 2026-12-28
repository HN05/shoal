//! What `shoal-runner` needs of the rest of the daemon for its triggers and
//! the CI jobs it runs, which the daemon implements here.
use std::sync::Arc;

use shoal_daemon_base::notifications::Coordinators;
use shoal_runner::daemon::{
    Agents, Assignments, Blockers, Daemon, Executions, Hub, JobContainers, Launches, Leases, Links,
    Messages, Permissions, Queue, Repositories, ReviewRequests, Settings, Spaces, Stops, Usage,
    Workspaces,
};

use crate::daemon::Manager;

mod agents;
mod containers;
mod executions;
mod firings;
mod hub;
mod job_workspaces;
mod links;
mod messages;
mod permissions;
mod records;
mod repositories;
mod review_requests;
mod spaces;

pub(crate) use records::RunnerRecords;
pub(crate) use shoal_daemon_base::jobs::JobStop;

impl Daemon for Manager {
    fn repositories(&self) -> &dyn Repositories {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn queue(&self) -> &dyn Queue {
        self
    }

    fn agents(&self) -> &dyn Agents {
        self
    }

    fn messages(&self) -> &dyn Messages {
        self
    }

    fn launches(self: Arc<Self>) -> Arc<dyn Launches> {
        self
    }

    fn review_requests(self: Arc<Self>) -> Arc<dyn ReviewRequests> {
        self
    }

    fn permissions(&self) -> &dyn Permissions {
        self
    }

    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn assignments(&self) -> &dyn Assignments {
        self
    }

    fn blockers(&self) -> &dyn Blockers {
        self
    }

    fn usage(&self) -> &dyn Usage {
        self
    }

    fn executions(&self) -> &dyn Executions {
        self
    }

    fn stops(&self) -> &dyn Stops {
        self
    }

    fn workspaces(&self) -> &dyn Workspaces {
        self
    }

    fn leases(&self) -> &dyn Leases {
        self
    }

    fn job_containers(&self) -> &dyn JobContainers {
        self
    }

    fn hub(&self) -> &dyn Hub {
        self
    }

    fn links(&self) -> &dyn Links {
        self
    }

    fn coordinators(&self) -> &dyn Coordinators {
        self
    }
}

#[cfg(test)]
mod tests;
