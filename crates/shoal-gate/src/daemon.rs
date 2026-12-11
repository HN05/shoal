use shoal_store::{Read, Write};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::notifications::About;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_interface_derive::interface;
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::config::permissions;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::views::Viewed;
use shoal_refs::CommitId;

use crate::{
    config::Effective,
    model::{Repository, Space},
};

pub trait Daemon: Send + Sync {
    fn spaces(&self) -> &dyn Spaces;
    fn worktrees(&self) -> &dyn Worktrees;
    fn repositories(&self) -> &dyn Repositories;
    fn settings(&self) -> &dyn Settings;
    fn queue(&self) -> &dyn Queue;
    fn alerts(&self) -> &dyn Alerts;
    fn links(&self) -> &dyn Links;
    fn permissions(&self) -> &dyn Permissions;
    fn notices(&self) -> &dyn Notices;
    fn approvals(&self) -> &dyn Approvals;
    fn proposals(&self) -> &dyn Proposals;
}

#[interface]
pub trait Spaces: Send + Sync {
    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;
}

#[interface]
pub trait Worktrees: Send + Sync {
    fn diff_base<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<CommitId>>;
}

#[interface]
pub trait Repositories: Send + Sync {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>>;

    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;
}

#[interface]
pub trait Settings: Send + Sync {
    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>>;
}

#[interface]
pub trait Queue: Send + Sync {
    /// The request and the admission end with the returned value.
    /// Protection calls `stop` to stop the run; a run it stopped asks again
    /// `after_stop`.
    fn admit<'a>(
        &'a self,
        repository: &'a RepositoryId,
        space: &'a SpaceId,
        after_stop: bool,
        stop: Box<dyn FnOnce() + Send + Sync>,
    ) -> BoxFuture<'a, Result<Box<dyn Admission + 'a>>>;

    fn hold_admission(&self, repository: &RepositoryId);
}

pub trait Admission: Send {
    fn admitted(&mut self) -> BoxFuture<'_, ()>;

    fn keep(self: Box<Self>);
}

#[interface]
pub trait Alerts: Send + Sync {
    fn tell_space<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, bool>;

    fn tell_coordinator<'a>(
        &'a self,
        name: &'a SpaceName,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Links: Send + Sync {
    fn view_items<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Viewed>>;
}

#[interface]
pub trait Permissions: Send + Sync {
    fn permissions<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<permissions::Permissions>>;
}

#[interface]
pub trait Notices: Send + Sync {
    fn notify(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()>;
}

#[interface]
pub trait Approvals: Send + Sync {
    fn approve<'a>(&'a self, allowed: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>>;

    fn announce<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()>;
}

#[interface]
pub trait Proposals: Send + Sync {
    fn prune_proposal_files<'a>(&'a self, denied: &'a ApprovalRequest) -> BoxFuture<'a, ()>;
}

/// The approval requests the gate decides, which it reads and changes in
/// the transactions that record its verdicts, so a verdict and the
/// request's state change as one. Its methods run on the store's thread,
/// so they are not futures.
#[interface]
pub trait Requests: Send + Sync {
    fn request(&self, read: &Read<'_>, key: &str) -> Result<Option<ApprovalRequest>>;

    fn give(&self, tx: &Write<'_>, key: &str) -> Result<bool>;

    fn deciding(&self, read: &Read<'_>) -> Result<Vec<ApprovalRequest>>;

    fn stranded(&self, read: &Read<'_>) -> Result<Vec<ApprovalRequest>>;

    fn allow(&self, tx: &Write<'_>, key: &str) -> Result<ApprovalRequest>;

    fn deny(&self, tx: &Write<'_>, key: &str) -> Result<ApprovalRequest>;

    fn escalate(
        &self,
        tx: &Write<'_>,
        key: &str,
        reason: &str,
        rule: &str,
    ) -> Result<ApprovalRequest>;

    fn unjudged(&self, tx: &Write<'_>, key: &str, reason: &str) -> Result<ApprovalRequest>;

    fn unapplied(
        &self,
        tx: &Write<'_>,
        key: &str,
        failure: &str,
    ) -> Result<Option<ApprovalRequest>>;
}
