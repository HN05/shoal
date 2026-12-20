//! Base workspaces: the workspace whose branch a stacked workspace builds
//! on.
use crate::Spaces;
use crate::model::EventCause;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_refs::BranchName;
use shoal_store::workspace_records::WorkspaceRow;
use shoal_store::{State, Write};
use std::path::Path;

use crate::refusal::{Reason, Refusal};
use crate::space_operations::SpaceOperations;
use anyhow::{Result, ensure};
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::state::SpaceOperationKind;

use crate::{
    git,
    model::{Workspace, WorkspaceRef, WrittenWorktree},
    {events::SpaceEvent, store},
};

impl Spaces {
    /// Whatever base workspace the other links.
    pub async fn branch_built_on(&self, workspace: &Workspace) -> Result<bool> {
        let Some(branch) = workspace.branch() else {
            return Ok(false);
        };
        let reference = git::local_ref(branch);
        let state = self.store.state();
        let others = shoal_store::spaces::workspace_rows_of(&state, workspace.repository_id());
        Ok((others.into_iter())
            .filter(|other| other.id != workspace.repository.worktree.id)
            .any(|other| {
                other.base().and_then(|base| base.reference.as_deref()) == Some(reference.as_str())
            }))
    }

    pub async fn branch_owner(&self, id: &SpaceId, branch: &BranchName) -> Result<Option<SpaceId>> {
        let repository_id = self.workspace_by_id(id).await?.repository_id().clone();
        self.branch_owner_in(&repository_id, branch).await
    }

    pub async fn branch_owner_in(
        &self,
        repository_id: &RepositoryId,
        branch: &BranchName,
    ) -> Result<Option<SpaceId>> {
        Ok(owner(&self.store.state(), repository_id, branch))
    }

    pub async fn check_base_workspace(&self, selector: &SpaceSelector, base: &str) -> Result<()> {
        let workspace = self.workspace(selector).await?;
        let state = self.store.state();
        let base = proposed_base(&state, &workspace, base)?;
        ensure_acyclic(&state, &workspace.id, &base)
    }

    /// Fails when it would not change.
    pub async fn set_base_workspace(
        &self,
        selector: &SpaceSelector,
        base: Option<String>,
    ) -> Result<Workspace> {
        let workspace = self.workspace(selector).await?;
        let base = base
            .as_deref()
            .map(|base| proposed_base(&self.store.state(), &workspace, base))
            .transpose()?;
        // The PR sweep restacks under a claim on the items of a base and the
        // workspaces stacked on it, so a change cannot land between its
        // retarget and its recorded move, nor stack a workspace on a base it
        // is removing.
        let wanted = Wanted::exclusive(ClaimKind::SpaceItems, base.iter().chain([&workspace.id]));
        let (id, repository_id) = (workspace.id.clone(), workspace.repository_id().clone());
        (self.claims)
            .write_unclaimed(wanted, move |tx| {
                change_base(tx, &repository_id, &id, base.as_ref())
            })
            .await?;
        self.workspace_by_id(&workspace.id).await
    }
}

fn proposed_base(state: &State, workspace: &Workspace, base: &str) -> Result<SpaceId> {
    workspace.require_branch("stacking on a base workspace")?;
    base_workspace(state, workspace.repository_id(), base)
}

/// Journals the change. Fails when nothing would change.
fn change_base(
    tx: &Write<'_>,
    repository_id: &RepositoryId,
    id: &SpaceId,
    base: Option<&SpaceId>,
) -> Result<()> {
    let base = match base {
        Some(base) => {
            ensure_base(&tx.state(), repository_id, base, base.as_str())?;
            ensure_acyclic(&tx.state(), id, base)?;
            Some(base_worktree(&tx.state(), base)?)
        }
        None => None,
    };
    let changed = rebase_if(tx, id, |current| current != base.as_ref(), base.as_ref());
    match &base {
        Some(_) => ensure!(changed, "the workspace already builds on that base"),
        None => ensure!(changed, "the workspace has no base workspace"),
    }
    record_base_changed(tx, id, EventCause::Manual)?;
    Ok(())
}

fn ensure_acyclic(state: &State, id: &SpaceId, base: &SpaceId) -> Result<()> {
    ensure!(
        !shoal_store::spaces::builds_on(state, base, id),
        "a workspace cannot build on itself or a workspace stacked on it"
    );
    Ok(())
}

/// Refuses a base that would make the workspace build on itself. The
/// caller holds the item claims of both, as every base change takes them.
pub fn stack_on(tx: &Write<'_>, id: &SpaceId, base: &SpaceId, cause: EventCause) -> Result<()> {
    ensure_acyclic(&tx.state(), id, base)?;
    let base = base_worktree(&tx.state(), base)?;
    rebase_if(tx, id, |_| true, Some(&base));
    record_base_changed(tx, id, cause)
}

/// Leaves a workspace that has a base already, as `shoal stack` gives one,
/// and one that `base` came to build on, which would make a cycle.
pub fn stack_unless_stacked(
    tx: &Write<'_>,
    id: &SpaceId,
    base: &SpaceId,
    cause: EventCause,
) -> Result<()> {
    let state = tx.state();
    let stacked = shoal_store::spaces::base_workspace(&state, id).is_some();
    if stacked || shoal_store::spaces::builds_on(&state, base, id) {
        return Ok(());
    }
    stack_on(tx, id, base, cause)
}

/// Move the workspace `id`, while it builds on `base`, onto `new_base`, or
/// off any base for `None`, journaling the change for `cause`. Returns
/// whether it still built on `base`.
pub fn replace_base(
    tx: &Write<'_>,
    id: &SpaceId,
    base: &SpaceId,
    new_base: Option<&SpaceId>,
    cause: EventCause,
) -> Result<bool> {
    let state = tx.state();
    let Some(base) = shoal_store::spaces::worktree_of(&state, base) else {
        return Ok(false);
    };
    let new_base = match new_base {
        Some(new_base) => Some(base_worktree(&state, new_base)?),
        None => None,
    };
    let changed = rebase_if(tx, id, |current| current == Some(&base), new_base.as_ref());
    if changed {
        record_base_changed(tx, id, cause)?;
    }
    Ok(changed)
}

/// The worktrees that build on the worktree `going` build on its own base
/// instead, or on none.
pub fn pass_on_base(tx: &Write<'_>, going: &WorktreeId) -> Result<()> {
    let state = tx.state();
    let Some(going) = shoal_store::spaces::worktree_row(&state, going) else {
        return Ok(());
    };
    let base = going.base_worktree_id.clone();
    let stacked: Vec<SpaceId> = (shoal_store::spaces::stacked_on(&state, &going.id).into_iter())
        .filter_map(|stacked| Some(shoal_store::spaces::worker(&state, stacked)?.id.clone()))
        .collect();
    for stacked in &stacked {
        rebase_if(tx, stacked, |_| true, base.as_ref());
        record_base_changed(tx, stacked, EventCause::Removed)?;
    }
    Ok(())
}

/// The worktree of the workspace `base`, which another builds on.
fn base_worktree(state: &State, base: &SpaceId) -> Result<WorktreeId> {
    (shoal_store::spaces::worktree_of(state, base))
        .ok_or_else(|| Refusal::new(Reason::NotFound, format!("no worktree of {base}")).into())
}

/// Have the worktree of the workspace `id` build on the worktree `base`, or
/// on none, while the base it builds on now is one `from` takes. Returns
/// whether it did.
fn rebase_if(
    tx: &Write<'_>,
    id: &SpaceId,
    from: impl FnOnce(Option<&WorktreeId>) -> bool,
    base: Option<&WorktreeId>,
) -> bool {
    let mut moved = false;
    crate::spaces::records::update_workspace(tx, id, |row| {
        if from(row.base_worktree_id.as_ref()) {
            row.base_worktree_id = base.cloned();
            moved = true;
        }
    });
    moved
}

fn record_base_changed(db: &Write<'_>, id: &SpaceId, cause: EventCause) -> Result<()> {
    let base_workspace = store::journal::base_of(&db.state(), id);
    let event = SpaceEvent::BaseChanged { base_workspace };
    store::journal::append_caused(db, id, event, Some(cause), None)
}

/// By number or ID, else by branch.
fn base_workspace(state: &State, repository_id: &RepositoryId, selector: &str) -> Result<SpaceId> {
    let selected = match SpaceSelector::parse(selector) {
        Ok(selector) => crate::spaces::selected(state, &selector)?,
        Err(_) => None,
    };
    if let Some(id) = selected
        && shoal_store::spaces::is_workspace(state, &id)
    {
        ensure_base(state, repository_id, &id, selector)?;
        return Ok(id);
    }
    Ok(owner(state, repository_id, &selector.into())
        .ok_or_else(|| Refusal::new(Reason::NotFound, format!("unknown workspace: {selector}")))?)
}

/// `shown` is how the refusal names it.
fn ensure_base(
    state: &State,
    repository_id: &RepositoryId,
    id: &SpaceId,
    shown: &str,
) -> Result<()> {
    let unknown = || Refusal::new(Reason::NotFound, format!("unknown workspace: {shown}"));
    let workspace = shoal_store::spaces::workspace_row(state, id).ok_or_else(unknown)?;
    let repository = shoal_store::spaces::repository_of(state, id).ok_or_else(unknown)?;
    ensure!(
        repository == *repository_id,
        "base workspace {shown} belongs to another repository"
    );
    ensure!(
        workspace.branch().is_some(),
        "base workspace {shown} is at a commit and has no branch to build on"
    );
    ensure!(
        !converting_to_chat(state, id),
        "base workspace {shown} becomes a chat, whose worktree goes; build on its branch without it"
    );
    Ok(())
}

/// The space that writes in the worktree the workspace `id` builds on.
pub(super) fn base_writer(state: &State, id: &SpaceId) -> Option<SpaceId> {
    let row = shoal_store::spaces::workspace_row(state, id)?;
    let base = row.base_worktree_id.as_ref()?;
    let written = crate::accesses::records::written(state, base)?;
    Some(written.writer()?.id.clone())
}

pub(super) fn load(state: &State, workspace: &mut Workspace) {
    let worktree = &workspace.repository.worktree;
    let row = shoal_store::spaces::worktree_row(state, &worktree.id);
    let base = row.and_then(|row| row.base_worktree_id.as_ref());
    let base = base.and_then(|base| crate::accesses::records::written(state, base));
    let stacked = shoal_store::spaces::stacked_on(state, &worktree.id).into_iter();
    let mut stacked: Vec<WrittenWorktree> = stacked
        .filter_map(|stacked| crate::accesses::records::written(state, &stacked.id))
        .collect();
    stacked.sort_by_key(|stacked| stacked.worktree.number);
    workspace.repository.worktree.base_worktree = base;
    workspace.repository.worktree.stacked_worktrees = stacked;
}

/// The workspace `id` as another names it, while it exists.
pub(super) fn workspace_ref(state: &State, id: &SpaceId) -> Option<WorkspaceRef> {
    Some(WorkspaceRef {
        id: id.clone(),
        name: shoal_store::space_records::name_of(state, id)?,
        branch: shoal_store::spaces::workspace_row(state, id)?
            .branch()
            .cloned(),
    })
}

/// The branch may be local or on a remote, and another workspace may own
/// it. An unresolvable base infers nothing; creation reports it.
pub(super) async fn base_branch(repo: &Path, base: &str) -> Result<Option<BranchName>> {
    if let Some((_, branch)) = git::remote_branch(repo, base).await? {
        return Ok(Some(branch));
    }
    let Ok(reference) = git::symbolic_revision(repo, base, git::run_isolated).await else {
        return Ok(None);
    };
    Ok(git::strip_local(reference.trim_end()).map(BranchName::from))
}

/// A workspace that becomes a chat is not one a new workspace may build on.
pub(super) fn owner(
    state: &State,
    repository_id: &RepositoryId,
    branch: &BranchName,
) -> Option<SpaceId> {
    let worktree = owning_worktree(state, repository_id, branch)?;
    Some(shoal_store::spaces::worker(state, worktree)?.id.clone())
}

/// The worktree on `branch` that a new workspace builds on, while there is
/// one.
pub(super) fn base_on(
    state: &State,
    repository_id: &RepositoryId,
    branch: &BranchName,
) -> Option<WorktreeId> {
    Some(owning_worktree(state, repository_id, branch)?.id.clone())
}

/// The worktree on `branch` that a new workspace may build on: not one
/// whose workspace becomes a chat.
fn owning_worktree<'a>(
    state: &'a State,
    repository_id: &RepositoryId,
    branch: &BranchName,
) -> Option<&'a WorkspaceRow> {
    (shoal_store::spaces::workspace_rows_of(state, repository_id).into_iter())
        .filter(|workspace| workspace.branch() == Some(branch))
        .find(|workspace| {
            shoal_store::spaces::worker(state, workspace)
                .is_some_and(|worker| !converting_to_chat(state, &worker.id))
        })
}

/// Once it does, nothing may build on it, as its worktree goes then.
fn converting_to_chat(state: &State, id: &SpaceId) -> bool {
    let kind = SpaceOperationKind::ToChat;
    shoal_store::operation_kinds::exists::<SpaceOperations>(state, id, kind)
}

#[cfg(test)]
mod tests;
