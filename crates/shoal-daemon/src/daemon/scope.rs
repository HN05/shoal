//! The scope of the daemon's callers. It is cooperative: the daemon checks
//! every scoped request, but scope is no security boundary against the OS
//! user.
use crate::{
    daemon::Manager,
    protocol::{ItemMethod, Operation},
};
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::Requester;
use shoal_daemon_base::callers::reach::Question;
pub(crate) use shoal_daemon_base::callers::reach::{Need, Reading};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::devices::VouchedDevice;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::space_names::SpaceSelector;

mod read_only;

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
    permitted(caller.access, method)?;
    let need = method.need();
    if let Some(target) = method.scope(manager, &caller).await? {
        confine_target(manager, &caller, target, need).await?;
    }
    Ok(caller)
}

/// Refuse `method` to a caller of `access` that may not change what it
/// would.
fn permitted(access: Access, method: &impl Scoped) -> Result<()> {
    match access {
        Access::Full => Ok(()),
        Access::ReadOnly => {
            ensure!(
                method.changes_nothing(),
                "a read-only scope only reads; this request would change something"
            );
            Ok(())
        }
    }
}

/// Why a space may not change a space whose worktree it reads.
const READER_READS: &str = "a reader changes nothing in the space whose worktree it reads";

/// Why a request may not go on in the space it targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refused {
    /// The space is one whose worktree the caller's space reads, which the
    /// request would change.
    Reader,
    /// The space is outside what the caller's answer to the question reaches.
    Outside,
}

/// Whether a request that needs `need` of a space goes on: where its caller
/// `answered` yes to the question for it, and where it only reads a space
/// whose worktree the caller's space `reads_worktree`.
fn refused(need: Need, answered: bool, reads_worktree: bool) -> Option<Refused> {
    match (answered, reads_worktree, need.reads()) {
        (true, _, _) | (false, true, true) => None,
        (false, true, false) => Some(Refused::Reader),
        (false, false, _) => Some(Refused::Outside),
    }
}

/// Refuse a `target` for which `caller` does not answer yes to `need`'s
/// question, except a space whose worktree the caller's space reads for a
/// request that only reads it, and name it by ID. A caller's own space on
/// another machine, which vouches for it, is its own.
pub(in crate::daemon) async fn confine_target(
    manager: &Manager,
    caller: &Caller,
    target: &mut SpaceSelector,
    need: Need,
) -> Result<()> {
    if caller.names_vouched_own(target) {
        return Ok(());
    }
    let space = manager.spaces.space(target).await?;
    let id = space.id.to_owned();
    let answered = (manager.coordination)
        .reaches(manager, caller, &id, need.question())
        .await?;
    let reads_worktree = match answered {
        true => false,
        false => manager
            .spaces
            .read_spaces(&caller.space_id)
            .await?
            .contains(&id),
    };
    let refusal = match refused(need, answered, reads_worktree) {
        None => None,
        Some(Refused::Reader) => Some(READER_READS.to_owned()),
        Some(Refused::Outside) => Some(unreached(&space.label())),
    };
    if let Some(refusal) = refusal {
        let refused =
            (manager.coordination).outside_scope(manager, caller, &id, refusal, need.question());
        return Err(refused.await?);
    }
    *target = SpaceSelector::id(&id);
    Ok(())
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
    /// it, returning the space the request targets, which must be the
    /// caller's own or one below it.
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>>;

    /// Whether the request only reads the space it targets, which a space
    /// may do in one whose worktree it reads.
    fn reads_space(&self) -> bool {
        false
    }

    /// The question whose answer lets the caller target a space: whether
    /// it reads the space, or whether it controls it.
    fn question(&self) -> Question {
        Question::Control
    }

    /// What the request needs of the space it targets.
    fn need(&self) -> Need {
        match (self.question(), self.reads_space()) {
            (Question::Read, _) => Need::Read(Reading::Only),
            (Question::Control, true) => Need::ReadControlled(Reading::Only),
            (Question::Control, false) => Need::Control,
        }
    }

    /// Whether the request changes nothing at all, which a read-only scope
    /// may send.
    fn changes_nothing(&self) -> bool {
        false
    }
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

    fn question(&self) -> Question {
        match self {
            Operation::Daemon(method) => method.question(),
            Operation::Repository(method) => method.question(),
            Operation::Workspace(method) => method.question(),
            Operation::Space(method) => method.question(),
            Operation::Place(method) => method.question(),
            Operation::Permission(method) => method.question(),
            Operation::Config(method) => method.question(),
            Operation::Diff(method) => method.question(),
            Operation::Merging(method) => method.question(),
            Operation::Removal(method) => method.question(),
            Operation::Recovery(method) => method.question(),
            Operation::Execution(method) => method.question(),
            Operation::Assignment(method) => method.question(),
            Operation::Agent(method) => method.question(),
            Operation::Chat(method) => method.question(),
            Operation::Conversion(method) => method.question(),
            Operation::Launch(method) => method.question(),
            Operation::Queue(method) => method.question(),
            Operation::Hold(method) => method.question(),
            Operation::Overview(method) => method.question(),
            Operation::Demo(method) => method.question(),
            Operation::File(method) => method.question(),
            Operation::Item(method) => method.question(),
            Operation::Ci(method) => method.question(),
            Operation::Branch(method) => method.question(),
            Operation::Alert(method) => method.question(),
            Operation::Operations(method) => method.question(),
            Operation::Thread(method) => method.question(),
            Operation::Edit(method) => method.question(),
            Operation::Review(method) => method.question(),
            Operation::Approval(method) => method.question(),
            Operation::Port(method) => method.question(),
            Operation::Secret(method) => method.question(),
            Operation::Resource(method) => method.question(),
            Operation::Simulator(method) => method.question(),
            Operation::Container(method) => method.question(),
            Operation::Subscription(method) => method.question(),
            Operation::Trigger(method) => method.question(),
            Operation::Hub(method) => method.question(),
            Operation::App(method) => method.question(),
            Operation::Machine(method) => method.question(),
            Operation::Device(method) => method.question(),
        }
    }

    /// The requests that only read state, and the selection of a space's
    /// items to look up, which may record what a forge host serves but
    /// changes nothing of the space.
    fn reads_space(&self) -> bool {
        self.reads_only() || matches!(self, Operation::Item(ItemMethod::SelectItems { .. }))
    }

    fn changes_nothing(&self) -> bool {
        read_only::allows(self)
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
