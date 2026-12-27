use crate::Spaces;
use crate::model::EventCause;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_refs::{BranchName, CommitId};
use shoal_store::workspace_records::WorkspaceRow;
use shoal_store::{State, Write};
use std::path::Path;

use crate::refusal::{Reason, Refusal};
use crate::space_operations::SpaceOperations;
use anyhow::{Result, ensure};
use shoal_protocol::state::SpaceOperationKind;

use crate::{
    git,
    model::{Access, Workspace, WorkspaceRef, WrittenWorktree},
    {events::SpaceEvent, store},
};

impl Spaces {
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

    /// Each worktree that others build on, with every space that writes it but
    /// works elsewhere, such as one that absorbed the space that worked there.
    pub fn bases_held_elsewhere(&self) -> Vec<(SpaceId, WorktreeId)> {
        held_elsewhere(&self.store.state())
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
}

/// What a workspace builds on: the ref its diff and reviews compare with,
/// and the worktree it stacks on while a workspace owns that branch.
/// `merged_head` is the HEAD of the base whose merge made the choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseChoice {
    pub worktree: Option<WorktreeId>,
    pub reference: String,
    pub merged_head: Option<CommitId>,
}

impl BaseChoice {
    /// The worktree of the workspace `base` and its local branch.
    pub(super) fn workspace(state: &State, base: &SpaceId) -> Result<Self> {
        Self::worktree(state, &base_worktree(state, base)?)
    }

    fn worktree(state: &State, base: &WorktreeId) -> Result<Self> {
        let row = shoal_store::spaces::worktree_row(state, base)
            .ok_or_else(|| Refusal::new(Reason::NotFound, format!("no worktree {base}")))?;
        let branch = row.branch().ok_or_else(|| {
            let number = row.worktree_number;
            anyhow::anyhow!("base worktree {number} has no branch to build on")
        })?;
        Ok(Self {
            worktree: Some(base.clone()),
            reference: git::local_ref(branch),
            merged_head: None,
        })
    }

    /// Whether it changes what the workspace's diff compares with or where
    /// it stacks.
    pub(super) fn changes(&self, row: &WorkspaceRow) -> bool {
        let reference = row.base().map(|base| base.reference.as_deref());
        row.base_worktree_id != self.worktree
            || reference.is_some_and(|reference| reference != Some(self.reference.as_str()))
    }

    /// A row whose preparation has not recorded its start yet takes only the
    /// worktree; recording the start records its ref.
    fn apply(&self, row: &mut WorkspaceRow) -> bool {
        let changes = self.changes(row);
        row.base_worktree_id = self.worktree.clone();
        if let Some(base) = row.base_mut() {
            base.reference = Some(self.reference.clone());
            base.merged_head = self.merged_head.clone();
        }
        changes
    }
}

/// The caller holds the item claims of the workspace and of the one that
/// owns its new base.
pub(super) fn choose_base(
    tx: &Write<'_>,
    id: &SpaceId,
    choice: &BaseChoice,
    cause: EventCause,
) -> Result<()> {
    let worktree = base_worktree(&tx.state(), id)?;
    move_if(tx, &worktree, |_| true, choice);
    record_base_changed(tx, id, cause)
}

pub(super) fn ensure_acyclic(state: &State, id: &SpaceId, base: &SpaceId) -> Result<()> {
    ensure!(
        !shoal_store::spaces::builds_on(state, base, id),
        "a workspace cannot build on itself or a workspace stacked on it"
    );
    Ok(())
}

/// At creation, whose recorded start already names the base's branch. The
/// caller holds the item claims of both, as every base change takes them.
pub fn stack_on(tx: &Write<'_>, id: &SpaceId, base: &SpaceId, cause: EventCause) -> Result<()> {
    ensure_acyclic(&tx.state(), id, base)?;
    let base = base_worktree(&tx.state(), base)?;
    let worktree = base_worktree(&tx.state(), id)?;
    link_if(tx, &worktree, |_| true, Some(&base));
    record_base_changed(tx, id, cause)
}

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

/// Where a restack moves a worktree off its merged base.
pub struct Restacked<'a> {
    /// A worktree to stack on, whose branch the moved one then compares with.
    pub new_base: Option<&'a WorktreeId>,
    /// The branch to compare with without a new base worktree.
    pub target: &'a str,
    pub merged_head: &'a CommitId,
}

/// Moves the worktree only while it still builds on `base`.
pub fn replace_base(
    tx: &Write<'_>,
    id: &WorktreeId,
    base: &WorktreeId,
    restacked: &Restacked<'_>,
    cause: EventCause,
) -> Result<bool> {
    let state = tx.state();
    let mut to = match restacked.new_base {
        Some(new_base) => BaseChoice::worktree(&state, new_base)?,
        None => BaseChoice {
            worktree: None,
            reference: restacked.target.to_owned(),
            merged_head: None,
        },
    };
    to.merged_head = Some(restacked.merged_head.clone());
    let changed = move_if(tx, id, |current| current == Some(base), &to);
    if changed {
        record_worktree_base_changed(tx, id, cause)?;
    }
    Ok(changed)
}

/// The worktrees stacked on a going one take its place: its base
/// worktree and the ref it compares with.
pub fn pass_on_base(tx: &Write<'_>, going: &WorktreeId) -> Result<()> {
    let state = tx.state();
    let Some(going) = shoal_store::spaces::worktree_row(&state, going) else {
        return Ok(());
    };
    let base = going.base_worktree_id.clone();
    let inherited = (going.base()).and_then(|start| {
        Some(BaseChoice {
            worktree: base.clone(),
            reference: start.reference.clone()?,
            merged_head: None,
        })
    });
    let stacked: Vec<WorktreeId> = (shoal_store::spaces::stacked_on(&state, &going.id).into_iter())
        .map(|stacked| stacked.id.clone())
        .collect();
    for stacked in &stacked {
        match &inherited {
            Some(choice) => move_if(tx, stacked, |_| true, choice),
            None => link_if(tx, stacked, |_| true, base.as_ref()),
        };
        record_worktree_base_changed(tx, stacked, EventCause::Removed)?;
    }
    Ok(())
}

fn held_elsewhere(state: &State) -> Vec<(SpaceId, WorktreeId)> {
    (shoal_store::spaces::ids(state).into_iter())
        .flat_map(|id| {
            let bases = held_bases(state, &id);
            bases.into_iter().map(move |base| (id.clone(), base))
        })
        .collect()
}

fn held_bases(state: &State, id: &SpaceId) -> Vec<WorktreeId> {
    let own = shoal_store::spaces::worktree_of(state, id);
    (crate::accesses::records::worktree_ids(state, id, Access::Write).into_iter())
        .filter(|written| own.as_ref() != Some(written))
        .filter(|written| !shoal_store::spaces::stacked_on(state, written).is_empty())
        .collect()
}

/// Whether the removal of the space `id` would take a worktree that others
/// build on and the space only holds.
pub(crate) fn takes_held_base(state: &State, id: &SpaceId) -> bool {
    let bases = held_bases(state, id);
    let taken = std::slice::from_ref(id);
    !crate::accesses::records::taken_by_step(state, id, taken, &bases).is_empty()
}

fn base_worktree(state: &State, base: &SpaceId) -> Result<WorktreeId> {
    (shoal_store::spaces::worktree_of(state, base))
        .ok_or_else(|| Refusal::new(Reason::NotFound, format!("no worktree of {base}")).into())
}

fn link_if(
    tx: &Write<'_>,
    id: &WorktreeId,
    from: impl FnOnce(Option<&WorktreeId>) -> bool,
    base: Option<&WorktreeId>,
) -> bool {
    let mut moved = false;
    crate::spaces::records::update_worktree(tx, id, |row| {
        if from(row.base_worktree_id.as_ref()) {
            row.base_worktree_id = base.cloned();
            moved = true;
        }
    });
    moved
}

fn move_if(
    tx: &Write<'_>,
    id: &WorktreeId,
    from: impl FnOnce(Option<&WorktreeId>) -> bool,
    to: &BaseChoice,
) -> bool {
    let mut moved = false;
    crate::spaces::records::update_worktree(tx, id, |row| {
        if from(row.base_worktree_id.as_ref()) {
            moved = to.apply(row);
        }
    });
    moved
}

/// In the log of the space that works there, while one does.
fn record_worktree_base_changed(tx: &Write<'_>, id: &WorktreeId, cause: EventCause) -> Result<()> {
    let state = tx.state();
    let worker = shoal_store::spaces::worktree_row(&state, id)
        .and_then(|row| shoal_store::spaces::worker(&state, row));
    match worker {
        Some(worker) => record_base_changed(tx, &worker.id, cause),
        None => Ok(()),
    }
}

fn record_base_changed(db: &Write<'_>, id: &SpaceId, cause: EventCause) -> Result<()> {
    let base_workspace = store::journal::base_of(&db.state(), id);
    let base_ref = crate::spaces::records::base_ref(db, id);
    let event = SpaceEvent::BaseChanged {
        base_workspace,
        base_ref,
    };
    store::journal::append_caused(db, id, event, Some(cause), None)
}

pub(super) fn ensure_base(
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

pub(super) fn workspace_ref(state: &State, id: &SpaceId) -> Option<WorkspaceRef> {
    Some(WorkspaceRef {
        id: id.clone(),
        name: shoal_store::space_records::name_of(state, id)?,
        branch: shoal_store::spaces::workspace_row(state, id)?
            .branch()
            .cloned(),
    })
}

/// An unresolvable base infers nothing; creation reports it.
pub(super) async fn base_branch(repo: &Path, base: &str) -> Result<Option<BranchName>> {
    if let Some((_, branch)) = git::remote_branch(repo, base).await? {
        return Ok(Some(branch));
    }
    let Ok(reference) = git::symbolic_revision(repo, base, git::run_isolated).await else {
        return Ok(None);
    };
    Ok(git::strip_local(reference.trim_end()).map(BranchName::from))
}

pub(super) fn owner(
    state: &State,
    repository_id: &RepositoryId,
    branch: &BranchName,
) -> Option<SpaceId> {
    let worktree = owning_worktree(state, repository_id, branch)?;
    Some(shoal_store::spaces::worker(state, worktree)?.id.clone())
}

pub(super) fn base_on(
    state: &State,
    repository_id: &RepositoryId,
    branch: &BranchName,
) -> Option<WorktreeId> {
    Some(owning_worktree(state, repository_id, branch)?.id.clone())
}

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

/// Nothing may build on a workspace that becomes a chat, as its worktree goes
/// then.
fn converting_to_chat(state: &State, id: &SpaceId) -> bool {
    let kind = SpaceOperationKind::ToChat;
    shoal_store::operation_kinds::exists::<SpaceOperations>(state, id, kind)
}

#[cfg(test)]
mod tests;
