//! The refusals of a move that would lose work or write its package into
//! what it ends.
use std::path::Path;

use anyhow::{Result, bail, ensure};

use crate::{
    client::connection::CommandPaths,
    model::{Space, SpaceHold, Spaces},
};
use shoal_core::transfer::{Carrying, Placed};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::removal::{RemovalCheck, SpaceRemovalCheck, UnsavedWork};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

/// A space that passed its move's check, with what ending it would delete
/// and the spaces below it that go with it, which its end takes too.
pub struct Checked {
    pub check: SpaceRemovalCheck,
    pub carried: Vec<Space>,
}

impl Checked {
    pub fn name(&self) -> &SpaceName {
        &self.check.space.name
    }

    pub fn id(&self) -> &SpaceId {
        &self.check.space.id
    }

    /// The space's holds, which ending it here releases.
    pub fn own_holds(&self) -> &[SpaceHold] {
        &self.check.space.holds
    }

    /// Consent to delete what the check shows and the spaces that go with
    /// it, the only spaces below it its end may take.
    pub fn unsaved(&self) -> UnsavedWork {
        let carried = (self.carried.iter()).map(|space| space.id.clone());
        UnsavedWork::confirming_taking(&self.check, carried.collect())
    }
}

/// What ending `space` would do for a move to the package `file`, with the
/// spaces below it that `carrying` carries, among the `spaces` there are.
/// Refuses a move that would lose work or end the space its package goes
/// into, naming each space that would.
pub async fn check_export(
    paths: &CommandPaths,
    space: Space,
    file: Option<&Path>,
    spaces: &Spaces,
    carrying: &Carrying,
) -> Result<Checked> {
    let carried = carried_spaces(spaces, &space.id, carrying);
    let name = space.name.clone();
    let ending = check_ending(paths, space, file).await;
    let mut refusals = Vec::new();
    for below in &carried {
        if let Err(error) = check_carried(paths, below, file).await {
            refusals.push(format!("{}: {error:#}", below.name));
        }
    }
    match ending {
        Ok(check) if refusals.is_empty() => Ok(Checked { check, carried }),
        Err(error) if refusals.is_empty() => Err(error),
        ending => {
            if let Err(error) = ending {
                refusals.insert(0, format!("{name}: {error:#}"));
            }
            bail!(
                "the spaces that would end with it cannot:\n  {}",
                refusals.join("\n  ")
            )
        }
    }
}

/// What ending `space` for a move would do, refusing a move that would lose
/// its work or end the space `file` goes into.
async fn check_ending(
    paths: &CommandPaths,
    space: Space,
    file: Option<&Path>,
) -> Result<SpaceRemovalCheck> {
    ensure_kept(&space)?;
    check_space_export(paths, &space.id, file).await
}

/// Refuse to end `space`, which goes with another, as [`check_ending`]
/// refuses a space it ends, or a worktree while another lifecycle
/// operation holds it.
async fn check_carried(paths: &CommandPaths, space: &Space, file: Option<&Path>) -> Result<()> {
    ensure_kept(space)?;
    let check = check_space_export(paths, &space.id, file).await?;
    check.ensure_settled()
}

/// Refuses a disposable space, whose removal keeps no record, which the
/// package is built from.
fn ensure_kept(space: &Space) -> Result<()> {
    ensure!(
        !space.disposable,
        "space {} is disposable, so its removal keeps nothing to move",
        space.name
    );
    Ok(())
}

/// The spaces among `spaces` that go with the space `id` as `carrying`
/// says, each after the spaces it waits for.
pub fn carried_spaces(spaces: &Spaces, id: &SpaceId, carrying: &Carrying) -> Vec<Space> {
    let placed: Vec<Placed<'_>> = spaces.iter().filter_map(Placed::space).collect();
    (shoal_core::transfer::carried_spaces(&placed, id, carrying).iter())
        .filter_map(|id| spaces.iter().find(|space| space.id == *id))
        .cloned()
        .collect()
}

/// What removing the space for a move would delete, refusing unsaved files
/// a checkpoint cannot keep and a package `file` inside its worktree.
async fn check_space_export(
    paths: &CommandPaths,
    space: &SpaceId,
    file: Option<&Path>,
) -> Result<SpaceRemovalCheck> {
    let checking = crate::client::removal::check(SpaceSelector::id(space), true);
    let shoal_protocol::removal::RemovalChecked::Space(check) = checking.send(paths).await? else {
        anyhow::bail!("the space waits in the hub's pool, which keeps nothing to export");
    };
    let check = *check;
    if let Some(worktree) = &check.worktree {
        ensure_worktree_exportable(worktree, file)?;
    }
    Ok(check)
}

/// Refuses unsaved files a checkpoint cannot keep, and a package `file`
/// inside the worktree.
fn ensure_worktree_exportable(worktree: &RemovalCheck, file: Option<&Path>) -> Result<()> {
    ensure!(
        !worktree.dirty || worktree.unsaved_files_archived,
        "a checkpoint cannot keep the uncommitted files (they include a nested repository, a changed submodule or an untracked file too large for a checkpoint); commit or remove them before moving it"
    );
    if let Some(file) = file {
        ensure!(
            !worktree.workspace.contains(file),
            "moving this workspace would delete {}. Save the archive outside the workspace",
            file.display()
        );
    }
    Ok(())
}

/// The `spaces` a move of them all packs into a package each: those that
/// do not go with another of them as `carrying` says, whose package carries
/// them, in the order given.
pub fn exported_alone(spaces: &[Space], tree: &Spaces, carrying: &Carrying) -> Vec<Space> {
    let carried: Vec<Space> = (spaces.iter())
        .flat_map(|space| carried_spaces(tree, &space.id, carrying))
        .collect();
    (spaces.iter())
        .filter(|space| !carried.iter().any(|carried| carried.id == space.id))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests;
