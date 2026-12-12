//! What the repositories' service needs of the rest of the daemon, which
//! the daemon implements here.
use shoal_daemon_base::notifications::Coordinators;
use shoal_repositories::daemon::{
    Agents, Branches, Containers, Daemon, Followers, Gate, Host, ImportedSessions, Imports,
    JobWorkspaces, Links, OutsideChats, Queue, Removals, Runner, SpaceFiles, Spaces, Worktrees,
};

use crate::daemon::Manager;

mod agents;
mod branches;
mod containers;
mod followers;
mod host;
mod occupants;
mod records;
mod retention;
mod spaces;

pub(crate) use records::RepositoryRecords;

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn removals(&self) -> &dyn Removals {
        self
    }

    fn worktrees(&self) -> &dyn Worktrees {
        self
    }

    fn outside_chats(&self) -> &dyn OutsideChats {
        self
    }

    fn imports(&self) -> &dyn Imports {
        self
    }

    fn followers(&self) -> &dyn Followers {
        self
    }

    fn gate(&self) -> &dyn Gate {
        self
    }

    fn runner(&self) -> &dyn Runner {
        self
    }

    fn job_workspaces(&self) -> &dyn JobWorkspaces {
        self
    }

    fn links(&self) -> &dyn Links {
        self
    }

    fn imported_sessions(&self) -> &dyn ImportedSessions {
        self
    }

    fn space_files(&self) -> &dyn SpaceFiles {
        self
    }

    fn agents(&self) -> &dyn Agents {
        self
    }

    fn branches(&self) -> &dyn Branches {
        self
    }

    fn host(&self) -> &dyn Host {
        self
    }

    fn containers(&self) -> &dyn Containers {
        self
    }

    fn queue(&self) -> &dyn Queue {
        self
    }

    fn coordinators(&self) -> &dyn Coordinators {
        self
    }
}

#[cfg(test)]
mod tests;
