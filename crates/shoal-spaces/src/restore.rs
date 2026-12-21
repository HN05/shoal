//! Restoring a removed space from its removal record: its record, links,
//! threads and agents, with its worktree where it had one.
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

use crate::model::{RemovedSpace, RestoredSpace};
use crate::scope::Caller;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::CloseCause;

enum Source {
    Local,
    Import,
}

impl Spaces {
    /// Refuses a space the hub lists on another machine, except one that
    /// machine reported moved away, and one whose machine is offline: that
    /// one it takes over from the hub's package, for a scoped `caller` as its
    /// `admin` permission allows. A move of the space's record that may have
    /// reached another machine settles first.
    pub async fn restore_space(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        parent: Option<&SpaceSelector>,
        caller: &Caller,
    ) -> Result<RestoredSpace> {
        if let Some(takeover) = self.takeover(daemon, selector).await? {
            self.ensure_takeover_allowed(daemon, caller, selector, parent)
                .await?;
            return self
                .take_over_from_package(daemon, takeover, parent, caller)
                .await;
        }
        if let Some(id) = selector.given_id() {
            daemon.hub().refuse_live_elsewhere(id).await?;
        }
        self.reopen_space(daemon, selector, parent, caller, Source::Local)
            .await
    }

    async fn claim_restore(&self, daemon: &dyn Daemon, removed: &RemovedSpace) -> Result<()> {
        if daemon.machines().this_machine().await?.is_none() {
            return Ok(());
        }
        if removed.completed {
            let id = removed.space_id.clone();
            self.store
                .write(move |tx| {
                    records::set_completion(tx, &id, false);
                    Ok(())
                })
                .await?;
        }
        daemon.hub().claim_restored(&removed.space_id).await
    }

    async fn reopen_space(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        parent: Option<&SpaceSelector>,
        caller: &Caller,
        source: Source,
    ) -> Result<RestoredSpace> {
        // Held until the space is back, so a move of its record to another
        // machine waits.
        let _record = match selector.given_id() {
            Some(id) => {
                let claim = self.claim_removal_records([id]).await?;
                self.settle_record_moves(daemon, id).await?;
                Some(claim)
            }
            None => None,
        };
        let removed = self.claim_removed_space(selector).await?;
        self.check_held_reopenable(daemon, &removed).await?;
        let mut warnings = Vec::new();
        let parent =
            (self.restored_parent(daemon, &removed, parent, caller, &mut warnings)).await?;
        if matches!(source, Source::Local) {
            self.claim_restore(daemon, &removed).await?;
        }
        (self.reopen_record(daemon, &removed, parent, &mut warnings)).await?;
        (self.reopen_held_worktrees(daemon, &removed, &mut warnings)).await;
        let id = &removed.space_id;
        self.give_priority(id, removed.priority).await?;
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
        self.restore_progress(id, removed.progress.as_deref())
            .await?;
        let session_files = self
            .restore_agents(daemon, &removed, id, &mut warnings)
            .await;
        if removed.saved_no_agent() {
            warnings.push(format!(
                "{} has no saved agent session. Shoal will start a new session",
                removed.name
            ));
        }
        self.keep_carried_launch(daemon, &removed).await?;
        (daemon.queue().keep_carried_runs(id, removed.runs.clone()))
            .await
            .context("keep the shoal run commands it carried")?;
        self.adopt_removal(&removed).await?;
        tell_failed_launch(daemon, &removed).await;
        self.tell_arrival(daemon, id).await;
        let space = (self.find_space(id).await?).context("the space was removed meanwhile")?;
        Ok(RestoredSpace {
            machine: None,
            space,
            removed,
            session_files,
            warnings,
            taken_over: None,
        })
    }

    /// Keep the launch of its agent that `removed` kept as the space's
    /// failed launch, which the resume of its agents queues once the space
    /// is prepared, or `shoal resume` does, as the record says. A launch not
    /// kept fails the restore.
    async fn keep_carried_launch(&self, daemon: &dyn Daemon, removed: &RemovedSpace) -> Result<()> {
        let Some(start) = removed.launch.clone() else {
            return Ok(());
        };
        (daemon.queue().keep_carried_launch(&removed.space_id, start))
            .await
            .context("keep the launch of its agent it carried")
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
        let (state, saved) = (self.store.state(), self.records.saved());
        let listed = saved.by_space(&state);
        let mut held = HashMap::new();
        for space in spaces.iter().filter(|space| space.id != *id) {
            let entries = listed.get(&space.id).map_or(&[][..], Vec::as_slice);
            let sessions = saved.running_sessions(&state, &space.id);
            for session in sessions
                .into_iter()
                .chain(entries.iter().filter_map(session_of))
            {
                held.entry(session).or_insert_with(|| space.name.clone());
            }
        }
        Ok(held)
    }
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

/// Tell the coordinator of the space `removed` kept that the launch of its
/// agent the record kept did not start, when it stays failed here.
async fn tell_failed_launch(daemon: &dyn Daemon, removed: &RemovedSpace) {
    let failed = removed
        .launch
        .as_ref()
        .and_then(|kept| kept.failed.as_deref());
    if let Some(error) = failed {
        (daemon.queue().tell_launch_failed(&removed.space_id, error)).await;
    }
}

mod access;
mod forwarded;
mod imports;
mod newer_copy;
pub mod packages;
mod parent;
mod record;
pub(crate) mod takeover_notes;

#[cfg(any(test, feature = "test-support"))]
pub use imports::SpaceImport;
pub use packages::PackageInput;
mod record_moves;
pub mod records;
pub mod takeovers;
pub(crate) mod worktree;

#[cfg(any(test, feature = "test-support"))]
pub use records::RESTORE_CLAIM;
pub use records::{kept_record_ids, rehome_removed_chat};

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
