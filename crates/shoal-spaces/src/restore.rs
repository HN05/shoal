//! Restoring a removed space from its removal record. Only opening its place
//! differs by kind.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::execution::recovery::{Copied, LastSession, SavedEntry, SavedValue, StoppedAgent};
use crate::follow_ups::{FollowUp, FollowUps};
use crate::opened_elsewhere::Followed;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::transcripts::CarriedSessionFile;
use std::collections::HashMap;

use anyhow::{Context, Result};

use crate::model::{OpenedWorkspace, RemovedSpace, RestoredChat, RestoredSpace, RestoredWorkspace};
use crate::scope::{Caller, Requester};
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::CloseCause;

impl Spaces {
    /// Refuses a space the hub lists on another machine, except one whose
    /// machine is offline: that one it takes over from the hub's package, for
    /// a scoped `caller` as its `admin` permission allows. A move of the
    /// space's record that may have reached another machine settles first.
    pub async fn restore_space(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        caller: &Caller,
    ) -> Result<RestoredSpace> {
        if let Some(takeover) = self.takeover(daemon, selector).await? {
            self.ensure_takeover_allowed(daemon, caller, selector)
                .await?;
            return self.take_over_from_package(daemon, takeover, caller).await;
        }
        if let Some(id) = selector.given_id() {
            daemon.hub().refuse_live_elsewhere(id).await?;
            self.refuse_kept_elsewhere(daemon, id).await?;
        }
        self.reopen_space(daemon, selector, caller).await
    }

    /// Opens the space below its recorded parent while that takes it, with
    /// its links, which `caller` relinks only where it may link. Restores
    /// what the record keeps of its agents, and the threads its removal
    /// closed, here and on other machines. The caller links its PRs, puts
    /// the session files in place and sets a workspace up. The record goes
    /// once the space is back.
    pub async fn reopen_space(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        caller: &Caller,
    ) -> Result<RestoredSpace> {
        // Held until the record goes, so its move to another machine waits.
        let _record = match selector.given_id() {
            Some(id) => {
                let claim = self.claim_removal_records([id]).await?;
                self.settle_record_moves(daemon, id).await?;
                Some(claim)
            }
            None => None,
        };
        let removed = self.claim_removed_space(selector).await?;
        let mut warnings = Vec::new();
        let parent = (self.restored_parent(daemon, &removed, caller, &mut warnings)).await?;
        let place = (self.reopen_place(daemon, &removed, parent, &mut warnings)).await?;
        let id = &removed.space_id;
        if let Err(error) = daemon
            .coordination()
            .reopen_threads(daemon.coordination_daemon(), id, CloseCause::Removal)
            .await
        {
            warnings.push(format!("its threads stay closed: {error:#}"));
        }
        let reopened = Followed::Reopened(CloseCause::Removal);
        let told = FollowUps::call(FollowUp::TellOtherMachines(id.clone(), reopened));
        self.follow_up(daemon, told).await?;
        warnings.extend(
            daemon
                .links()
                .relink_space(id, &removed.links, caller)
                .await,
        );
        let session_files = self
            .restore_agents(daemon, &removed, id, &mut warnings)
            .await;
        queue_carried_review(daemon, &removed, &mut warnings).await;
        if removed.saved_no_agent() {
            warnings.push(format!(
                "{} saved no session of its agent, whose restore starts a new one",
                removed.name
            ));
        }
        // Queued before the record goes, so a crash between keeps the launch.
        (self.queue_carried_launch(daemon, &removed, &mut warnings)).await;
        self.adopt_removal(&removed).await?;
        let restored = Restored {
            removed,
            session_files,
            warnings,
        };
        self.restored(place, restored).await
    }

    /// Queue the launch of its agent that `removed` carried from the machine
    /// its package came from, which waits for the space's preparation, as
    /// it waited there. One that does not queue leaves a warning, and the
    /// space opens without its agent.
    async fn queue_carried_launch(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        warnings: &mut Vec<String>,
    ) {
        let Some(start) = removed.launch.clone() else {
            return;
        };
        let queued = async {
            let space = (self.find_space(&removed.space_id).await?)
                .context("the space was removed meanwhile")?;
            let follows = (start.pr, Vec::new());
            (daemon.queue())
                .queue_start_agent((&space, true), start.launch, follows)
                .await
        };
        if let Err(error) = queued.await {
            warnings.push(format!(
                "the launch of its agent did not queue, so shoal start --in {} starts it: {error:#}",
                removed.space_id
            ));
        }
    }

    /// A workspace's worktree goes back on its branch at the removed HEAD
    /// with its unsaved files; a chat is recorded, stopped, where it ran.
    async fn reopen_place(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        parent: Option<SpaceId>,
        warnings: &mut Vec<String>,
    ) -> Result<Place> {
        match removed.workspace() {
            Some(_) => (self
                .reopen_worktree(daemon, removed, parent, warnings)
                .await)
                .map(|opened| Place::Worktree(Box::new(opened))),
            None => {
                (self.reopen_chat_place(daemon, removed, parent).await).map(|()| Place::Workdir)
            }
        }
    }

    async fn restored(&self, place: Place, restored: Restored) -> Result<RestoredSpace> {
        let Restored {
            removed,
            session_files,
            warnings,
        } = restored;
        Ok(match place {
            Place::Worktree(opened) => RestoredSpace::Workspace(Box::new(RestoredWorkspace {
                opened: *opened,
                removed,
                session_files,
                warnings,
            })),
            Place::Workdir => {
                let chat = (self.find_space(&removed.space_id).await?)
                    .context("the chat was removed meanwhile")?;
                RestoredSpace::Chat(Box::new(RestoredChat {
                    chat,
                    removed,
                    session_files,
                    warnings,
                }))
            }
        })
    }

    /// Those [`Self::scoped_restore_refusal`] lets `caller` restore.
    pub async fn restorable_spaces(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<Vec<RemovedSpace>> {
        let removed = self.removed_spaces().await?;
        let mut restorable = Vec::new();
        for space in removed {
            if self
                .scoped_restore_refusal(daemon, &space, caller)
                .await?
                .is_none()
            {
                restorable.push(space);
            }
        }
        Ok(restorable)
    }

    /// By ID.
    pub async fn removed_space(&self, selector: &SpaceSelector) -> Result<RemovedSpace> {
        (self.removed_spaces().await?.into_iter())
            .find(|removed| selector.given_id() == Some(&removed.space_id))
            .with_context(|| format!("no restorable space {selector}; shoal restore lists them"))
    }

    pub async fn ensure_restorable_by(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        caller: &Caller,
    ) -> Result<()> {
        let removed = self.restorable_space(daemon, selector).await?;
        match self
            .scoped_restore_refusal(daemon, &removed, caller)
            .await?
        {
            Some(refusal) => Err(refusal),
            None => Ok(()),
        }
    }

    /// Refuses a restore `caller`'s scope does not allow: its place, and a
    /// chat's worktree and permissions. The spaces outside the scope are
    /// refused together, so that its command asks to reach them at once.
    async fn scoped_restore_refusal(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        caller: &Caller,
    ) -> Result<Option<anyhow::Error>> {
        if caller.restores_at_top_level() {
            return Ok(None);
        }
        let placed = self.scoped_place_refusal(daemon, removed, caller).await?;
        let hosted = self.scoped_chat_refusal(daemon, removed, caller).await?;
        let refusals = [placed, hosted].into_iter().flatten().map(Err);
        Ok(OutsideReach::together(refusals).err())
    }

    /// The restore puts the space below its recorded parent, space 0 for a
    /// top-level one. It is refused when that space is gone or outside the
    /// caller's scope, which makes the restore the user's unless the
    /// caller's command may ask to reach it.
    async fn scoped_place_refusal(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        caller: &Caller,
    ) -> Result<Option<anyhow::Error>> {
        let name = &removed.name;
        let Some(parent) = &removed.parent else {
            let root = SpaceId::root();
            let message = format!("{name} was at the top level, so restoring it is the user's");
            return self.unless_reached(daemon, caller, &root, message).await;
        };
        let here = self.find_space(&parent.id).await?;
        if here.is_none() && daemon.hub().space_elsewhere(&parent.id).await.is_some() {
            return match daemon.hub().reaches_elsewhere(caller, &parent.id).await? {
                true => Ok(None),
                false => {
                    let outside = outside_parent(name, &parent.name);
                    self.unless_reached(daemon, caller, &parent.id, outside)
                        .await
                }
            };
        }
        match here {
            None => Ok(Some(anyhow::anyhow!(
                "{name} was below {}, which is gone, so restoring it is the user's",
                parent.name
            ))),
            Some(_) => {
                let outside = outside_parent(name, &parent.name);
                self.unless_reached(daemon, caller, &parent.id, outside)
                    .await
            }
        }
    }

    /// The refusal, saying `message`, of what needs the space `id`, unless
    /// `caller`'s scope reaches it.
    async fn unless_reached(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        id: &SpaceId,
        message: String,
    ) -> Result<Option<anyhow::Error>> {
        let coordination = daemon.coordination();
        if coordination
            .reaches(daemon.coordination_daemon(), caller, id)
            .await?
        {
            return Ok(None);
        }
        let refused = coordination.outside_scope(daemon.coordination_daemon(), caller, id, message);
        Ok(Some(refused.await?))
    }

    /// Refuses a chat the caller could not start: one in the worktree of a
    /// workspace outside its scope, or with permissions its own space does
    /// not hold. A workspace that is gone is the restore's own refusal.
    async fn scoped_chat_refusal(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        caller: &Caller,
    ) -> Result<Option<anyhow::Error>> {
        let Some(kept) = removed.chat() else {
            return Ok(None);
        };
        let name = &removed.name;
        if let Some(workspace) = &kept.workspace
            && self.find_space(&workspace.id).await?.is_some()
        {
            let message = format!(
                "{name} ran in the worktree of {}, outside this space's scope, so restoring it is the user's",
                workspace.name
            );
            if let Some(refusal) = self
                .unless_reached(daemon, caller, &workspace.id, message)
                .await?
            {
                return Ok(Some(refusal));
            }
        }
        let repository = removed.repository_id.as_ref();
        let held = (daemon.coordination().ensure_caller_holds(
            daemon.coordination_daemon(),
            caller,
            &kept.narrowing,
            repository,
        ))
        .await;
        Ok(held.err().map(|error| {
            anyhow::anyhow!("{name} was given permissions this space does not hold: {error:#}")
        }))
    }

    /// Saves their stopped agents and last sessions. An agent whose session
    /// another space here holds starts from a fork of it, as a copy's does.
    /// Returns the session files an import carried, for the caller to put
    /// in place. Each fork and each failure adds a warning.
    pub async fn restore_agents(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        id: &SpaceId,
        warnings: &mut Vec<String>,
    ) -> Vec<CarriedSessionFile> {
        let session_files = (self.imported_sessions(daemon, removed))
            .await
            .unwrap_or_else(|error| {
                warnings.push(format!("cannot keep the agents' session files: {error:#}"));
                Vec::new()
            });
        let (agents, last_sessions) = self
            .forking_held_sessions(daemon, removed, id, warnings)
            .await;
        let saved = daemon.agents().save_restored(id, agents, last_sessions);
        if let Err(error) = saved.await {
            warnings.push(format!(
                "cannot save stopped agents and last sessions for shoal resume: {error:#}"
            ));
        }
        session_files
    }

    /// Marks each agent whose session another space here holds to start
    /// from a fork of it, with a warning naming that space.
    async fn forking_held_sessions(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        id: &SpaceId,
        warnings: &mut Vec<String>,
    ) -> (Vec<StoppedAgent>, Vec<LastSession>) {
        let held = (self.sessions_held_elsewhere(daemon, id).await).unwrap_or_else(|error| {
            warnings.push(format!(
                "cannot read the sessions other spaces hold: {error:#}"
            ));
            HashMap::new()
        });
        let mut agents = removed.agents.clone();
        for agent in &mut agents {
            let record = &mut agent.record;
            if let Some(holder) = (record.session.as_ref()).and_then(|session| held.get(session)) {
                record.copied.get_or_insert(HELD_ELSEWHERE);
                warnings.push(forked(&record.agent, holder));
            }
        }
        let mut last_sessions = removed.last_sessions.clone();
        for last in &mut last_sessions {
            if let Some(holder) = (last.session.as_ref()).and_then(|session| held.get(session)) {
                last.copied.get_or_insert(HELD_ELSEWHERE);
                warnings.push(forked(&last.agent, holder));
            }
        }
        (agents, last_sessions)
    }

    /// Running or stopped, each with the name of a space that holds it.
    async fn sessions_held_elsewhere(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<HashMap<AgentSessionId, SpaceName>> {
        let spaces = self.present_spaces(daemon).await?;
        let (records, others) = (self.records.clone(), spaces.clone());
        let id = id.clone();
        (self.store)
            .read(move |db| {
                let saved = records.saved();
                let listed = saved.by_space(db)?;
                let mut held = HashMap::new();
                for space in others.iter().filter(|space| space.id != id) {
                    let entries = listed.get(&space.id).map_or(&[][..], Vec::as_slice);
                    let sessions = saved.running_sessions(db, &space.id)?;
                    for session in sessions
                        .into_iter()
                        .chain(entries.iter().filter_map(session_of))
                    {
                        held.entry(session).or_insert_with(|| space.name.clone());
                    }
                }
                Ok(held)
            })
            .await
    }

    /// The recorded parent while it exists and takes the space, as a start
    /// places a child, or runs on another joined machine. Otherwise none,
    /// with a warning naming the parent. A scoped `caller` restores only
    /// below the recorded parent, within its scope, so it gets a refusal
    /// instead.
    pub async fn restored_parent(
        &self,
        daemon: &dyn Daemon,
        removed: &RemovedSpace,
        caller: &Caller,
        warnings: &mut Vec<String>,
    ) -> Result<Option<SpaceId>> {
        let Some(parent) = removed.parent.clone() else {
            return Ok(None);
        };
        let (repository, space) = (removed.repository_id.clone(), removed.space_id.clone());
        let elsewhere = self.find_space(&parent.id).await?.is_none()
            && daemon.hub().space_elsewhere(&parent.id).await.is_some();
        let taken = match elsewhere {
            true => {
                (daemon.hub().ensure_parent_elsewhere(
                    Some(&space),
                    repository.as_ref(),
                    &parent.id,
                ))
                .await
            }
            false => {
                let id = parent.id.clone();
                (self.store)
                    .read(move |tx| {
                        Ok(super::tree::ensure_parent(
                            tx,
                            repository.as_ref(),
                            &space,
                            &id,
                        ))
                    })
                    .await?
            }
        };
        match taken {
            Ok(()) => Ok(Some(parent.id)),
            Err(error) if !caller.restores_at_top_level() => Err(error.context(format!(
                "{} goes below {} only, which cannot take it",
                removed.name, parent.name
            ))),
            Err(error) => {
                warnings.push(format!(
                    "{} opens at the top level, since its parent {} ({}) cannot take it: {error:#}",
                    removed.name, parent.name, parent.id
                ));
                Ok(None)
            }
        }
    }
}

/// A workspace's new worktree, or the place a chat ran in, where it is
/// recorded again.
enum Place {
    Worktree(Box<OpenedWorkspace>),
    Workdir,
}

struct Restored {
    removed: RemovedSpace,
    session_files: Vec<CarriedSessionFile>,
    warnings: Vec<String>,
}

/// A restored agent whose session another space holds starts from a fork of
/// it, as a copy's does.
const HELD_ELSEWHERE: Copied = Copied {
    earlier_files: false,
    held_elsewhere: true,
};

fn forked(agent: &crate::agent::Agent, holder: &SpaceName) -> String {
    format!("the {agent} session continues from a fork, since {holder} holds it too")
}

pub mod chats;
/// Adds a warning when the review cannot run here.
async fn queue_carried_review(
    daemon: &dyn Daemon,
    removed: &RemovedSpace,
    warnings: &mut Vec<String>,
) {
    let Some(review) = removed
        .workspace()
        .and_then(|kept| kept.pending_review.clone())
    else {
        return;
    };
    let queued = daemon
        .reviews()
        .queue_carried_review(&removed.space_id, review);
    if let Err(error) = queued.await {
        warnings.push(format!(
            "the review it carried is not queued here: {error:#}"
        ));
    }
}

mod imports;
pub mod packages;

#[cfg(any(test, feature = "test-support"))]
pub use imports::SpaceImport;
pub use packages::PackageInput;
mod record_moves;
pub mod records;
pub mod takeovers;
mod worktree;

#[cfg(any(test, feature = "test-support"))]
pub use records::RESTORE_CLAIM;
pub use records::rekey_converted;
pub use records::{kept_record_ids, rehome_removed_chat};

/// That `name` was below `parent`, which the caller's scope does not reach.
fn outside_parent(name: &impl std::fmt::Display, parent: &impl std::fmt::Display) -> String {
    format!("{name} was below {parent}, outside this space's scope, so restoring it is the user's")
}

/// The session the stopped agent or last session `entry` keeps, if any.
fn session_of(entry: &SavedEntry) -> Option<AgentSessionId> {
    match &entry.value {
        SavedValue::Stopped(record) => record.session.clone(),
        SavedValue::LastSession(last) => last.session.clone(),
        SavedValue::Command(_) => None,
    }
}

#[cfg(test)]
mod tests;
