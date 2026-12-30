//! What a conversion waits for before its next step, which the relocation
//! goes by and the space's overview shows.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::conversion_status::{ConversionKind, ConversionStatus, ConversionWait};
use shoal_protocol::state::WorkspaceState;

use super::handoff::Continues;
use super::steps::{Step, ToWorkspaceState};
use super::{Conversion, Pending};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::RunningAgent;

#[derive(Debug, Clone, Copy)]
struct Facts {
    /// None for a chat.
    workspace: Option<WorkspaceState>,
    /// The conversion's request still makes the worktree or has yet to record
    /// its preparation.
    opening: bool,
    preparing: bool,
}

/// The event the conversion waits for next. A turn that ended already holds
/// up nothing, which its caller asks only once a turn is what it waits for.
fn waits(step: Step, facts: Facts) -> Option<ConversionWait> {
    if step.restarts() || step == Step::ToWorkspace(ToWorkspaceState::Undoing) {
        return None;
    }
    let Step::ToWorkspace(state) = step else {
        return Some(ConversionWait::Turn);
    };
    match facts.workspace {
        Some(WorkspaceState::Failed) => Some(ConversionWait::Repair),
        Some(WorkspaceState::Ready) if !facts.opening && !facts.preparing => {
            Some(ConversionWait::Turn)
        }
        _ if state == ToWorkspaceState::Creating && !facts.preparing => {
            Some(ConversionWait::Worktree)
        }
        _ => Some(ConversionWait::Setup),
    }
}

fn made_of_the_space(pending: &Pending) -> ConversionKind {
    match pending {
        Pending::Workspace(_) => ConversionKind::ToWorkspace,
        Pending::Chat(_) => ConversionKind::ToChat,
        Pending::Agent(to) => match to.taking.continues {
            Some(Continues::Leaves(_)) => ConversionKind::ToMode,
            Some(Continues::Resumes(_)) | None => ConversionKind::ToAgent,
        },
        Pending::Directory(_) => ConversionKind::ToDirectory,
    }
}

impl Spaces {
    pub(super) async fn conversion_waits(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        conversion: &Conversion,
    ) -> Result<Option<ConversionWait>> {
        let space = self.find_space(id).await?;
        let workspace = space.and_then(|space| space.to_workspace());
        let facts = Facts {
            workspace: workspace.map(|workspace| workspace.state),
            // Read first, so a preparation recorded meanwhile is seen.
            opening: self.opening_worktrees.contains(id),
            preparing: self.preparation_under_way(id),
        };
        match waits(conversion.step, facts) {
            Some(ConversionWait::Turn)
                if self.converting_turn_ended(daemon, id, conversion).await? =>
            {
                Ok(None)
            }
            waits => Ok(waits),
        }
    }

    async fn converting_turn_ended(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        conversion: &Conversion,
    ) -> Result<bool> {
        let execution = match &conversion.pending {
            Pending::Workspace(_) => None,
            Pending::Chat(to) => Some(&to.chat.execution),
            Pending::Agent(to) => Some(&to.execution),
            Pending::Directory(to) => Some(&to.execution),
        };
        let theirs = |agent: &RunningAgent| match execution {
            Some(execution) => agent.ran_as(execution),
            None => agent.space_id == *id,
        };
        daemon.executions().turn_ended(id, &theirs).await
    }

    /// How far the recorded conversion of the space `id` is.
    pub(crate) async fn conversion_status(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<ConversionStatus>> {
        let Some(conversion) = super::pending::conversion(&self.store.state(), id)? else {
            return Ok(None);
        };
        let waits = match conversion.claimed {
            true => None,
            false => self.conversion_waits(daemon, id, &conversion).await?,
        };
        Ok(Some(ConversionStatus {
            operation: conversion.id.into(),
            kind: made_of_the_space(&conversion.pending),
            step: conversion.step.to_string(),
            held: conversion.pending.held(),
            waits,
        }))
    }
}

#[cfg(test)]
mod tests;
