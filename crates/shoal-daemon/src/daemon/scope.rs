//! The scope of the daemon's callers. It is cooperative: the daemon checks
//! every scoped request, but scope is no security boundary against the OS
//! user.
use crate::{
    daemon::Manager,
    protocol::{ItemMethod, Operation, ThreadMethod},
};
use anyhow::{Result, ensure};
use shoal_daemon_base::callers::Requester;
use shoal_ids::space_ids::SpaceId;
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
/// `docs/design/spaces.md` defines it. Optional space filters default
/// to the caller's own; other targets must name one of them. A request
/// without a token is the user's.
pub(crate) async fn authorize(
    manager: &Manager,
    token: Option<&ScopeToken>,
    method: &mut impl Scoped,
) -> Result<Caller> {
    let caller = match token {
        Some(token) => caller_of(manager, token).await?,
        None => Caller::root().clone(),
    };
    // A scope that reaches every space confines no request.
    if caller.reaches_every_space() {
        return Ok(caller);
    }
    permitted(caller.access, method)?;
    let reads_only = method.reads_space();
    if let Some(target) = method.scope(manager, &caller).await? {
        confine_target(manager, &caller, target, reads_only).await?;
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
        Access::Review(_) => {
            ensure!(
                method.changes_nothing() || method.writes_review(),
                "a review run only reads, opens its findings with shoal thread open, reopens a \
                 fixed one with shoal send and submits its review with shoal review submit"
            );
            Ok(())
        }
        Access::Answer(_) => {
            ensure!(
                method.changes_nothing() || method.posts(),
                "an answer run only reads and posts its answer with shoal send in the thread it \
                 answers"
            );
            Ok(())
        }
    }
}

/// Why a space may not change a space whose worktree it reads.
const READER_READS: &str = "a reader changes nothing in the space whose worktree it reads; ask the user, or that space's agent, to change it";

/// Refuse a `target` outside `caller`'s scope, except a space whose worktree
/// the caller's space reads for a request that only `reads` it, and name it
/// by ID. A
/// caller's own space on another machine, which vouches for it, is its
/// own.
pub(in crate::daemon) async fn confine_target(
    manager: &Manager,
    caller: &Caller,
    target: &mut SpaceSelector,
    reads: bool,
) -> Result<()> {
    if caller.names_vouched_own(target) {
        return Ok(());
    }
    let space = manager.spaces.space(target).await?;
    let id = space.id.to_owned();
    if !manager.coordination.reaches(manager, caller, &id).await? {
        let read = manager.spaces.read_spaces(&caller.space_id).await?;
        let refusal = match (read.contains(&id), reads) {
            (true, true) => None,
            (true, false) => Some(READER_READS.to_owned()),
            (false, _) => Some(unreached(&space.label())),
        };
        if let Some(refusal) = refusal {
            let refused = manager
                .coordination
                .outside_scope(manager, caller, &id, refusal);
            return Err(refused.await?);
        }
    }
    *target = SpaceSelector::id(&id);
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

    /// Whether the request changes nothing at all, which a read-only scope
    /// may send.
    fn changes_nothing(&self) -> bool {
        false
    }

    /// Whether the request writes a review run's own review, which that
    /// run's scope may send.
    fn writes_review(&self) -> bool {
        false
    }

    /// Whether the request posts in a thread, which an answer run's scope
    /// may send, in the thread it answers.
    fn posts(&self) -> bool {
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

    fn writes_review(&self) -> bool {
        read_only::writes_review(self)
    }

    fn posts(&self) -> bool {
        matches!(self, Operation::Thread(ThreadMethod::Post { .. }))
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
        .ensure_reaches_named(manager, caller, workspace, message)
        .await
}
