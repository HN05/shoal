//! Base workspaces: the workspace whose branch a stacked workspace builds
//! on.
use crate::Spaces;
use crate::model::EventCause;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::BranchName;
use shoal_store::{Read, Write};
use std::path::Path;

use crate::refusal::{Reason, Refusal};
use crate::space_operations::SpaceOperations;
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::state::SpaceOperationKind;

use crate::{
    git,
    model::{Workspace, WorkspaceRef},
    {events::SpaceEvent, store},
};

impl Spaces {
    /// Whatever base workspace the other links.
    pub async fn branch_built_on(&self, workspace: &Workspace) -> Result<bool> {
        let Some(branch) = workspace.branch() else {
            return Ok(false);
        };
        let reference = git::local_ref(branch);
        let (id, repository) = (workspace.id.clone(), workspace.repository_id().clone());
        self.store
            .read(move |tx| {
                store::exists(
                    tx,
                    "SELECT 1 FROM workspaces JOIN spaces USING(id)
                        WHERE workspaces.base_ref=?1 AND id<>?2 AND spaces.repository_id=?3",
                    params![reference, id, repository],
                )
            })
            .await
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
        let (repository_id, branch) = (repository_id.clone(), branch.clone());
        (self.store)
            .read(move |tx| owner(tx, &repository_id, &branch))
            .await
    }

    /// Fails when it would not change.
    pub async fn set_base_workspace(
        &self,
        selector: &SpaceSelector,
        base: Option<String>,
    ) -> Result<Workspace> {
        let workspace = self.workspace(selector).await?;
        if base.is_some() {
            workspace.require_branch("stacking on a base workspace")?;
        }
        let repository_id = workspace.repository_id().clone();
        let base = match base {
            Some(base) => Some(
                self.store
                    .read(move |db| base_workspace(db, &repository_id, &base))
                    .await?,
            ),
            None => None,
        };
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

/// Journals the change. Fails when nothing would change.
fn change_base(
    tx: &Write<'_>,
    repository_id: &RepositoryId,
    id: &SpaceId,
    base: Option<&SpaceId>,
) -> Result<()> {
    if let Some(base) = base {
        ensure_base(&tx.read(), repository_id, base, base.as_str())?;
        ensure_acyclic(&tx.read(), id, base)?;
    }
    let changed = tx.execute(
        "UPDATE workspaces SET base_workspace_id=?2 WHERE id=?1 AND base_workspace_id IS NOT ?2",
        params![id, base],
    )?;
    crate::spaces::records::put_records(tx, id)?;
    match &base {
        Some(_) => ensure!(changed > 0, "the workspace already builds on that base"),
        None => ensure!(changed > 0, "the workspace has no base workspace"),
    }
    record_base_changed(tx, id, EventCause::Manual)?;
    Ok(())
}

fn ensure_acyclic(db: &Read<'_>, id: &SpaceId, base: &SpaceId) -> Result<()> {
    ensure!(
        !builds_on(db, base, id)?,
        "a workspace cannot build on itself or a workspace stacked on it"
    );
    Ok(())
}

/// Directly or through the workspaces stacked between.
pub fn builds_on(db: &Read<'_>, id: &SpaceId, base: &SpaceId) -> Result<bool> {
    store::exists(
        db,
        "WITH RECURSIVE chain(id) AS (
            SELECT ?1 UNION SELECT base_workspace_id FROM workspaces
            JOIN chain USING(id) WHERE base_workspace_id IS NOT NULL
        ) SELECT 1 FROM chain WHERE id=?2",
        [id, base],
    )
}

/// Refuses a base that would make the workspace build on itself. The
/// caller holds the item claims of both, as every base change takes them.
pub fn stack_on(tx: &Write<'_>, id: &SpaceId, base: &SpaceId, cause: EventCause) -> Result<()> {
    ensure_acyclic(&tx.read(), id, base)?;
    tx.execute(
        "UPDATE workspaces SET base_workspace_id=?2 WHERE id=?1",
        params![id, base],
    )?;
    crate::spaces::records::put_records(tx, id)?;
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
    let stacked = store::exists(
        tx,
        "SELECT 1 FROM workspaces WHERE id=?1 AND base_workspace_id IS NOT NULL",
        [id],
    )?;
    if stacked || builds_on(&tx.read(), base, id)? {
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
    let changed = tx.execute(
        "UPDATE workspaces SET base_workspace_id=?3 WHERE id=?1 AND base_workspace_id=?2",
        params![id, base, new_base],
    )?;
    crate::spaces::records::put_records(tx, id)?;
    if changed > 0 {
        record_base_changed(tx, id, cause)?;
    }
    Ok(changed > 0)
}

/// The workspaces that build on the workspace `id`, which is going, build
/// on its own base instead, or on none.
pub fn pass_on_base(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let stacked = tx
        .prepare(
            "UPDATE workspaces SET base_workspace_id=(
                SELECT base_workspace_id FROM workspaces WHERE id=?1
            ) WHERE base_workspace_id=?1 RETURNING id",
        )?
        .query_map([id], |row| row.get::<_, SpaceId>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for stacked in &stacked {
        crate::spaces::records::put_records(tx, stacked)?;
        record_base_changed(tx, stacked, EventCause::Removed)?;
    }
    Ok(())
}

fn record_base_changed(db: &Write<'_>, id: &SpaceId, cause: EventCause) -> Result<()> {
    let base_workspace = store::journal::base_of(&db.state(), id);
    let event = SpaceEvent::BaseChanged { base_workspace };
    store::journal::append_caused(db, id, event, Some(cause), None)
}

/// By number or ID, else by branch.
fn base_workspace(db: &Read<'_>, repository_id: &RepositoryId, selector: &str) -> Result<SpaceId> {
    let selected = match SpaceSelector::parse(selector) {
        Ok(selector) => crate::spaces::selected(db, &selector)?,
        Err(_) => None,
    };
    if let Some(id) = selected
        && shoal_store::spaces::is_workspace(db.state(), &id)
    {
        ensure_base(db, repository_id, &id, selector)?;
        return Ok(id);
    }
    Ok(owner(db, repository_id, &selector.into())?
        .ok_or_else(|| Refusal::new(Reason::NotFound, format!("unknown workspace: {selector}")))?)
}

/// `shown` is how the refusal names it.
fn ensure_base(
    db: &Read<'_>,
    repository_id: &RepositoryId,
    id: &SpaceId,
    shown: &str,
) -> Result<()> {
    let repository = db
        .query_row(
            "SELECT repository_id FROM spaces JOIN workspaces USING(id) WHERE id=?1",
            [id],
            |row| row.get::<_, RepositoryId>(0),
        )
        .optional()?
        .ok_or_else(|| Refusal::new(Reason::NotFound, format!("unknown workspace: {shown}")))?;
    ensure!(
        repository == *repository_id,
        "base workspace {shown} belongs to another repository"
    );
    ensure!(
        store::exists(
            db,
            "SELECT 1 FROM workspaces WHERE id=?1 AND branch IS NOT NULL",
            [id]
        )?,
        "base workspace {shown} is at a commit and has no branch to build on"
    );
    ensure!(
        !converting_to_chat(db.state(), id),
        "base workspace {shown} becomes a chat, whose worktree goes; build on its branch without it"
    );
    Ok(())
}

pub(super) fn load(db: &Read<'_>, workspace: &mut Workspace) -> Result<()> {
    workspace.base_workspace = db
        .prepare_cached(
            "SELECT base.id,space.record AS space_record,base.branch FROM workspaces stacked
             JOIN workspaces base ON base.id=stacked.base_workspace_id
             JOIN spaces space ON space.id=base.id WHERE stacked.id=?1",
        )?
        .query_row([&workspace.id], row)
        .optional()?;
    let mut stacked: Vec<WorkspaceRef> = db
        .prepare_cached(
            "SELECT id,spaces.record AS space_record,branch FROM spaces JOIN workspaces USING(id)
             WHERE base_workspace_id=?1",
        )?
        .query_map([&workspace.id], row)?
        .collect::<rusqlite::Result<_>>()?;
    stacked.sort_by(|a, b| a.name.cmp(&b.name));
    workspace.stacked_workspaces = stacked;
    Ok(())
}

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorkspaceRef> {
    Ok(WorkspaceRef {
        id: row.get(0)?,
        name: shoal_store::space_records::name(row, "space_record")?,
        branch: row.get(2)?,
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
    db: &Read<'_>,
    repository_id: &RepositoryId,
    branch: &BranchName,
) -> Result<Option<SpaceId>> {
    let mut statement = db.prepare(
        "SELECT id FROM spaces JOIN workspaces USING(id) WHERE repository_id=?1 AND branch=?2",
    )?;
    let found = statement.query_map(params![repository_id, branch], |row| row.get(0))?;
    for id in found {
        let id: SpaceId = id?;
        if !converting_to_chat(db.state(), &id) {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// Once it does, nothing may build on it, as its worktree goes then.
fn converting_to_chat(state: &shoal_store::State, id: &SpaceId) -> bool {
    let kind = SpaceOperationKind::ToChat;
    shoal_store::operation_kinds::exists::<SpaceOperations>(state, id, kind)
}

#[cfg(test)]
mod tests;
