//! The scope of the daemon's callers. It is cooperative: the daemon checks
//! every scoped request, but scope is no security boundary against the OS
//! user.
use crate::{daemon::Manager, protocol::Operation};
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::Requester;
use shoal_daemon_base::callers::reach::Question;
pub(crate) use shoal_daemon_base::callers::reach::{Need, Reading};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::devices::VouchedDevice;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::space_names::SpaceSelector;

#[cfg(test)]
pub(crate) use shoal_coordination::scope::ScopedExecution;
pub use shoal_coordination::scope::{Access, Caller, ScopeRefusal, unreached};

/// The caller `token` stands for: a process of a space here, or one
/// another machine vouches for, the user's among them. An unknown token
/// fails.
pub(crate) async fn caller_of(manager: &Manager, token: &ScopeToken) -> Result<Caller> {
    match manager.hub.vouched_caller(token) {
        Some(vouched) => Ok(vouched),
        None => (manager.coordination.caller(manager, token).await?)
            .ok_or_else(|| anyhow::anyhow!("expired or unknown workspace scope")),
    }
}

/// Resolve `token`, which may stand for a caller another machine vouches
/// for, and confine `method` to the spaces the caller's scope reaches, as
/// [`confine`] does. A request without a token is the user's.
pub(crate) async fn authorize(
    manager: &Manager,
    token: Option<&ScopeToken>,
    method: &mut impl Scoped,
) -> Result<Caller> {
    let caller = sender(manager, token, None).await?;
    confine(manager, caller, method).await
}

/// The caller that sent a request: the device the gateway vouched for,
/// else the one `token` stands for, the user without one.
pub(crate) async fn sender(
    manager: &Manager,
    token: Option<&ScopeToken>,
    device: Option<&VouchedDevice>,
) -> Result<Caller> {
    Ok(match (device, token) {
        (Some(device), _) => Caller::device(device.clone()),
        (None, Some(token)) => caller_of(manager, token).await?,
        (None, None) => Caller::root().clone(),
    })
}

/// Confine `method` to the spaces `caller`'s scope reaches, as
/// `docs/design/spaces.md` defines it. Optional space filters default to
/// the caller's own; other targets must name one of them.
pub(crate) async fn confine(
    manager: &Manager,
    caller: Caller,
    method: &mut impl Scoped,
) -> Result<Caller> {
    // A scope that reaches every space confines no request.
    if caller.controls_every_space() {
        return Ok(caller);
    }
    let need = method.need();
    permitted(caller.access, need)?;
    if let Some(target) = method.scope(manager, &caller).await? {
        confine_target(manager, &caller, target, need).await?;
    }
    Ok(caller)
}

/// Refuse a request that needs `need` to a caller of `access` that may
/// not change what it would.
fn permitted(access: Access, need: Need) -> Result<()> {
    match access {
        Access::Full => Ok(()),
        Access::ReadOnly => {
            ensure!(
                need.changes_nothing(),
                "a read-only scope only reads; this request would change something"
            );
            Ok(())
        }
    }
}

/// Refuse a `target` whose request needs `need` there unless `caller`
/// meets it, and name it by ID.
pub(in crate::daemon) async fn confine_target(
    manager: &Manager,
    caller: &Caller,
    target: &mut SpaceSelector,
    need: Need,
) -> Result<()> {
    (manager.coordination)
        .confine(manager, caller, target, need)
        .await
}

/// Refuse `caller` giving the space `reader` read access to the worktree
/// of the space `target` unless it may, as the decision of giving access
/// says, and name the target by ID. A target without a worktree takes the
/// read question of the space itself, which refuses it later.
pub(in crate::daemon) async fn confine_read(
    manager: &Manager,
    caller: &Caller,
    reader: &SpaceSelector,
    target: &mut SpaceSelector,
) -> Result<()> {
    if caller.names_vouched_own(target) {
        return Ok(());
    }
    let space = manager.spaces.space(target).await?;
    let coordination = &manager.coordination;
    match space.worktree() {
        Some(worktree) => {
            let reader = manager.spaces.space(reader).await?.id;
            let giving = (&reader, shoal_protocol::model::Access::Read, false);
            let message = shoal_coordination::scope::unreached_worktree(&space.label());
            let gives =
                coordination.ensure_gives_access(manager, caller, &worktree.id, giving, message);
            gives.await?
        }
        None => (coordination.ensure_reaches(manager, caller, &space, Question::Read)).await?,
    }
    *target = SpaceSelector::id(&space.id);
    Ok(())
}

/// A request whose access a scoped caller's scope decides.
pub(crate) trait Scoped {
    /// Refuse what `caller`'s scope does not allow and narrow the rest to
    /// it, returning the space the request targets, for which the caller
    /// must meet the request's need.
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>>;

    /// What the request needs of the space it targets, which also says
    /// whether a read-only scope may send it.
    fn need(&self) -> Need;
}

impl Scoped for Operation {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        match self {
            Operation::Daemon(method) => method.scope(manager, caller).await,
            Operation::Repository(method) => method.scope(manager, caller).await,
            Operation::Workspace(method) => method.scope(manager, caller).await,
            Operation::Space(method) => method.scope(manager, caller).await,
            Operation::Place(method) => method.scope(manager, caller).await,
            Operation::Permission(method) => method.scope(manager, caller).await,
            Operation::Config(method) => method.scope(manager, caller).await,
            Operation::Diff(method) => method.scope(manager, caller).await,
            Operation::Merging(method) => method.scope(manager, caller).await,
            Operation::Removal(method) => method.scope(manager, caller).await,
            Operation::Recovery(method) => method.scope(manager, caller).await,
            Operation::Execution(method) => method.scope(manager, caller).await,
            Operation::Assignment(method) => method.scope(manager, caller).await,
            Operation::Agent(method) => method.scope(manager, caller).await,
            Operation::Chat(method) => method.scope(manager, caller).await,
            Operation::Conversion(method) => method.scope(manager, caller).await,
            Operation::Launch(method) => method.scope(manager, caller).await,
            Operation::Queue(method) => method.scope(manager, caller).await,
            Operation::Hold(method) => method.scope(manager, caller).await,
            Operation::Overview(method) => method.scope(manager, caller).await,
            Operation::Demo(method) => method.scope(manager, caller).await,
            Operation::File(method) => method.scope(manager, caller).await,
            Operation::Item(method) => method.scope(manager, caller).await,
            Operation::Ci(method) => method.scope(manager, caller).await,
            Operation::Branch(method) => method.scope(manager, caller).await,
            Operation::Alert(method) => method.scope(manager, caller).await,
            Operation::Operations(method) => method.scope(manager, caller).await,
            Operation::Thread(method) => method.scope(manager, caller).await,
            Operation::Edit(method) => method.scope(manager, caller).await,
            Operation::Review(method) => method.scope(manager, caller).await,
            Operation::Approval(method) => method.scope(manager, caller).await,
            Operation::Port(method) => method.scope(manager, caller).await,
            Operation::Secret(method) => method.scope(manager, caller).await,
            Operation::Resource(method) => method.scope(manager, caller).await,
            Operation::Simulator(method) => method.scope(manager, caller).await,
            Operation::Container(method) => method.scope(manager, caller).await,
            Operation::Subscription(method) => method.scope(manager, caller).await,
            Operation::Trigger(method) => method.scope(manager, caller).await,
            Operation::Hub(method) => method.scope(manager, caller).await,
            Operation::App(method) => method.scope(manager, caller).await,
            Operation::Machine(method) => method.scope(manager, caller).await,
            Operation::Device(method) => method.scope(manager, caller).await,
        }
    }

    fn need(&self) -> Need {
        match self {
            Operation::Daemon(method) => method.need(),
            Operation::Repository(method) => method.need(),
            Operation::Workspace(method) => method.need(),
            Operation::Space(method) => method.need(),
            Operation::Place(method) => method.need(),
            Operation::Permission(method) => method.need(),
            Operation::Config(method) => method.need(),
            Operation::Diff(method) => method.need(),
            Operation::Merging(method) => method.need(),
            Operation::Removal(method) => method.need(),
            Operation::Recovery(method) => method.need(),
            Operation::Execution(method) => method.need(),
            Operation::Assignment(method) => method.need(),
            Operation::Agent(method) => method.need(),
            Operation::Chat(method) => method.need(),
            Operation::Conversion(method) => method.need(),
            Operation::Launch(method) => method.need(),
            Operation::Queue(method) => method.need(),
            Operation::Hold(method) => method.need(),
            Operation::Overview(method) => method.need(),
            Operation::Demo(method) => method.need(),
            Operation::File(method) => method.need(),
            Operation::Item(method) => method.need(),
            Operation::Ci(method) => method.need(),
            Operation::Branch(method) => method.need(),
            Operation::Alert(method) => method.need(),
            Operation::Operations(method) => method.need(),
            Operation::Thread(method) => method.need(),
            Operation::Edit(method) => method.need(),
            Operation::Review(method) => method.need(),
            Operation::Approval(method) => method.need(),
            Operation::Port(method) => method.need(),
            Operation::Secret(method) => method.need(),
            Operation::Resource(method) => method.need(),
            Operation::Simulator(method) => method.need(),
            Operation::Container(method) => method.need(),
            Operation::Subscription(method) => method.need(),
            Operation::Trigger(method) => method.need(),
            Operation::Hub(method) => method.need(),
            Operation::App(method) => method.need(),
            Operation::Machine(method) => method.need(),
            Operation::Device(method) => method.need(),
        }
    }
}

/// The refusal of a request no workspace process may send.
pub(super) fn denied() -> anyhow::Error {
    anyhow::anyhow!(
        "workspace processes can only inspect their worktree, execute or set up there, manage its resources, and sync their repository"
    )
}

/// Refuse `caller` a record of a workspace outside its scope.
pub(super) async fn inspect_owner(
    manager: &Manager,
    caller: &Caller,
    workspace: &SpaceId,
    kind: &str,
) -> Result<()> {
    let message = format!("workspace processes inspect only {kind} in their workspace tree");
    (manager.coordination)
        .ensure_reaches_named(manager, caller, workspace, message, Question::Control)
        .await
}

#[cfg(test)]
mod tests;
