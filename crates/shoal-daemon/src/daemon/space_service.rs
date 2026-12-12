//! What the spaces service needs of the rest of the daemon, which the
//! daemon implements here, one module per interface.
use shoal_coordination::Coordination;
use shoal_spaces::Spaces;

use crate::daemon::Manager;

mod agents;
mod demos;
mod hub;
mod leases;
mod links;
mod operations;
mod records;
mod repositories;
mod reviews;
mod runner;

pub(crate) use records::SpaceRecords;

#[cfg(test)]
pub(crate) mod tests;
impl shoal_spaces::daemon::Daemon for Manager {
    fn spaces(&self) -> &Spaces {
        &self.spaces
    }

    fn coordination(&self) -> &Coordination {
        &self.coordination
    }

    fn coordination_daemon(&self) -> &dyn shoal_coordination::daemon::Daemon {
        self
    }

    fn operations(&self) -> &dyn shoal_spaces::daemon::Operations {
        self
    }

    fn items(&self) -> &dyn shoal_spaces::daemon::Items {
        self
    }

    fn links(&self) -> &dyn shoal_spaces::daemon::Links {
        self
    }

    fn assignees(&self) -> &dyn shoal_spaces::daemon::Assignees {
        self
    }

    fn pull_requests(&self) -> &dyn shoal_spaces::daemon::PullRequests {
        self
    }

    fn merges(&self) -> &dyn shoal_spaces::daemon::Merges {
        self
    }

    fn agents(&self) -> &dyn shoal_spaces::daemon::Agents {
        self
    }

    fn callers(&self) -> &dyn shoal_spaces::daemon::Callers {
        self
    }

    fn queue(&self) -> &dyn shoal_spaces::daemon::Queue {
        self
    }

    fn executions(&self) -> &dyn shoal_spaces::daemon::Executions {
        self
    }

    fn stops(&self) -> &dyn shoal_spaces::daemon::Stops {
        self
    }

    fn places(&self) -> &dyn shoal_spaces::daemon::Places {
        self
    }

    fn messages(&self) -> &dyn shoal_spaces::daemon::Messages {
        self
    }

    fn watches(&self) -> &dyn shoal_spaces::daemon::Watches {
        self
    }

    fn repositories(&self) -> &dyn shoal_spaces::daemon::Repositories {
        self
    }

    fn syncs(&self) -> &dyn shoal_spaces::daemon::Syncs {
        self
    }

    fn seeds(&self) -> &dyn shoal_spaces::daemon::Seeds {
        self
    }

    fn settings(&self) -> &dyn shoal_spaces::daemon::Settings {
        self
    }

    fn config_rejections(&self) -> &dyn shoal_spaces::daemon::ConfigRejections {
        self
    }

    fn hub(&self) -> &dyn shoal_spaces::daemon::Hub {
        self
    }

    fn machines(&self) -> &dyn shoal_spaces::daemon::Machines {
        self
    }

    fn relay(&self) -> &dyn shoal_spaces::daemon::Relay {
        self
    }

    fn usage(&self) -> &dyn shoal_spaces::daemon::Usage {
        self
    }

    fn shown_spaces<'a>(
        &'a self,
        caller: &'a crate::daemon::scope::Caller,
        question: shoal_daemon_base::callers::reach::Question,
    ) -> futures_util::future::BoxFuture<'a, anyhow::Result<Vec<crate::model::Space>>> {
        Box::pin(Manager::shown_spaces(self, caller, question))
    }

    fn claims(&self) -> &dyn shoal_spaces::daemon::Claims {
        self
    }

    fn runner(&self) -> &dyn shoal_spaces::daemon::Runner {
        self
    }

    fn reviews(&self) -> &dyn shoal_spaces::daemon::Reviews {
        self
    }

    fn gate(&self) -> &dyn shoal_spaces::daemon::Gate {
        self
    }

    fn leases(&self) -> &dyn shoal_spaces::daemon::Leases {
        self
    }

    fn demos(&self) -> &dyn shoal_spaces::daemon::Demos {
        self
    }
}
