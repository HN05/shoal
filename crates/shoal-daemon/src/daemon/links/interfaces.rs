//! The daemon as links reach it: `Manager` provides each interface.
use shoal_daemon_base::notifications::Coordinators;
use shoal_links::daemon::{
    Agents, Alerts, Approvals, Conflicts, Daemon, Gate, Hub, IssueBlockers, Leftovers, Messages,
    Permissions, Progress, Relay, Repositories, Reviews, Routing, Scope, Settings, Spaces, Usage,
};

use crate::daemon::Manager;

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn conflicts(&self) -> &dyn Conflicts {
        self
    }

    fn progress(&self) -> &dyn Progress {
        self
    }

    fn issue_blockers(&self) -> &dyn IssueBlockers {
        self
    }

    fn leftovers(&self) -> &dyn Leftovers {
        self
    }

    fn usage(&self) -> &dyn Usage {
        self
    }

    fn repositories(&self) -> &dyn Repositories {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn agents(&self) -> &dyn Agents {
        self
    }

    fn messages(&self) -> &dyn Messages {
        self
    }

    fn hub(&self) -> &dyn Hub {
        self
    }

    fn relay(&self) -> &dyn Relay {
        self
    }

    fn routing(&self) -> &dyn Routing {
        self
    }

    fn scope(&self) -> &dyn Scope {
        self
    }

    fn permissions(&self) -> &dyn Permissions {
        self
    }

    fn approvals(&self) -> &dyn Approvals {
        self
    }

    fn alerts(&self) -> &dyn Alerts {
        self
    }

    fn coordinators(&self) -> &dyn Coordinators {
        self
    }

    fn gate(&self) -> &dyn Gate {
        self
    }

    fn reviews(&self) -> &dyn Reviews {
        self
    }
}
