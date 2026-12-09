//! What the gate needs of the rest of the daemon, one interface per
//! capability of the subsystem that provides it.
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

/// The rest of the daemon, which each operation of the gate that reaches
/// beyond it takes, as one interface per capability.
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

/// The spaces whose requests the gate decides.
#[interface]
pub trait Spaces: Send + Sync {
    /// The space `id`, a workspace or a chat.
    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>>;
}

/// The worktrees of the workspaces whose work the gate judges.
#[interface]
pub trait Worktrees: Send + Sync {
    /// The commit `shoal diff` compares the workspace `id` with.
    fn diff_base<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<CommitId>>;
}

/// The registered repositories the gate runs in.
#[interface]
pub trait Repositories: Send + Sync {
    /// The registered repository `id`.
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>>;

    /// Every registered repository.
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>>;
}

/// The settings the gate runs under.
#[interface]
pub trait Settings: Send + Sync {
    /// The settings of the repository `id` itself, which no branch's own
    /// config file changes.
    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>>;
}

/// The agent queue, which admits the gate's runs.
#[interface]
pub trait Queue: Send + Sync {
    /// Ask for admission in `repository` for a one-shot run serving the
    /// space `space`, which waits in the queue at that space's rank. The
    /// request and the admission end with the returned value. Protection
    /// calls `stop` to stop the run; a run it stopped asks again
    /// `after_stop`.
    fn admit<'a>(
        &'a self,
        repository: &'a RepositoryId,
        space: &'a SpaceId,
        after_stop: bool,
        stop: Box<dyn FnOnce() + Send + Sync>,
    ) -> BoxFuture<'a, Result<Box<dyn Admission + 'a>>>;

    /// Hold an admission in `repository` until the daemon restarts, for a
    /// run a stopped daemon left whose processes could not be proven
    /// stopped.
    fn hold_admission(&self, repository: &RepositoryId);
}

/// A one-shot run's admission in the agent queue, until it is dropped.
pub trait Admission: Send {
    /// Wait until admission lets the run start.
    fn admitted(&mut self) -> BoxFuture<'_, ()>;

    /// Keep the admission of a run whose processes may still be running
    /// until the daemon restarts.
    fn keep(self: Box<Self>);
}

/// The alerts coordination routes to a space's agents, wherever it runs,
/// and to its coordinator.
#[interface]
pub trait Alerts: Send + Sync {
    /// Tell the agents of the space `id`, wherever it runs, `message`, an
    /// alert of `kind`; whether it was queued for them.
    fn tell_space<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, bool>;

    /// Tell the coordinator of the space `id`, named `name`, about one of
    /// the gate's decisions, in an alert of `kind`.
    fn tell_coordinator<'a>(
        &'a self,
        name: &'a SpaceName,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, ()>;
}

/// The issues and PRs linked to spaces.
#[interface]
pub trait Links: Send + Sync {
    /// The issues and PRs linked to the space `id` as `shoal view` reads
    /// them, without their comments.
    fn view_items<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Viewed>>;
}

/// The permissions of spaces.
#[interface]
pub trait Permissions: Send + Sync {
    /// The permissions of the space `id` for an action in `repository`.
    fn permissions<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<permissions::Permissions>>;
}

/// The notifications the user receives.
#[interface]
pub trait Notices: Send + Sync {
    /// Tell the user `message`, of `kind`, about what `about` names.
    fn notify(&self, about: About, kind: AlertKind, message: String) -> BoxFuture<'_, ()>;
}

/// The approvals that carry out the gate's verdicts.
#[interface]
pub trait Approvals: Send + Sync {
    /// Approve `allowed`, which the gate allowed, as the user's approval
    /// would.
    fn approve<'a>(&'a self, allowed: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>>;

    /// Tell whoever decides the pending `request` about it.
    fn announce<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()>;
}

/// The links' proposals, which keep the files they attach.
#[interface]
pub trait Proposals: Send + Sync {
    /// Remove the files a denied proposal attached.
    fn prune_proposal_files<'a>(&'a self, denied: &'a ApprovalRequest) -> BoxFuture<'a, ()>;
}

/// The approval requests the gate decides, which it reads and changes in
/// the transactions that record its verdicts, so a verdict and the
/// request's state change as one. Its methods run on the store's thread,
/// so they are not futures.
#[interface]
pub trait Requests: Send + Sync {
    /// The request stored under `key`.
    fn request(&self, read: &Read<'_>, key: &str) -> Result<Option<ApprovalRequest>>;

    /// Hand the pending, unrouted request stored under `key` to the gate;
    /// false when it is no longer one to hand over.
    fn give(&self, tx: &Write<'_>, key: &str) -> Result<bool>;

    /// The pending requests the gate is deciding, oldest first.
    fn deciding(&self, read: &Read<'_>) -> Result<Vec<ApprovalRequest>>;

    /// The pending requests the gate allowed whose approval never started.
    fn stranded(&self, read: &Read<'_>) -> Result<Vec<ApprovalRequest>>;

    /// Record that the gate allowed the request stored under `key`.
    fn allow(&self, tx: &Write<'_>, key: &str) -> Result<ApprovalRequest>;

    /// Deny the request stored under `key`, as the gate did.
    fn deny(&self, tx: &Write<'_>, key: &str) -> Result<ApprovalRequest>;

    /// Pass the request stored under `key` on, for `reason`, quoting the
    /// case `rule`.
    fn escalate(
        &self,
        tx: &Write<'_>,
        key: &str,
        reason: &str,
        rule: &str,
    ) -> Result<ApprovalRequest>;

    /// Give the request stored under `key`, which the gate cannot judge for
    /// `reason`, to the normal route.
    fn unjudged(&self, tx: &Write<'_>, key: &str, reason: &str) -> Result<ApprovalRequest>;

    /// Give the allowed request stored under `key`, whose approval failed
    /// with `failure`, to the normal route while it is still pending.
    fn unapplied(
        &self,
        tx: &Write<'_>,
        key: &str,
        failure: &str,
    ) -> Result<Option<ApprovalRequest>>;
}
