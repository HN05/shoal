//! Claims on saved agents and stopped commands that a restore run outside
//! the daemon takes, so only one restore takes each. The store records each
//! claim with the row it holds, as `docs/design/daemon.md#claims` says. A
//! claim lasts until the restored agent's start forgets what it took, the
//! restore releases it, its claimant's process ends, or the daemon starts.
use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::{Result, bail, ensure};
use shoal_daemon_base::claims::ClaimId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::processes::Identity;
use shoal_protocol::saved::{ClaimedSaved, SavedCommand};
use shoal_protocol::space_names::SpaceSelector;

use super::rows;
use crate::Agents;
use crate::daemon::Daemon;
use crate::execution::recovery::{RecordExt as _, SavedEntry, SavedKind, SavedValue};
use crate::follow_ups::FollowUps;
use crate::resumes::continue_review;

impl Agents {
    /// Claim, for a restore its caller runs, the saved agent or last session
    /// of `execution` in the existing space `selector` names, with the
    /// stopped commands no other restore holds, which its agent is told of,
    /// as it is of a review it has pending.
    /// Refuses one that a restore holds or whose execution is still
    /// recorded.
    pub async fn claim_saved(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: &ExecutionId,
        claimant: Identity,
    ) -> Result<ClaimedSaved> {
        let space = daemon.spaces().space(selector).await?;
        self.release_abandoned_claims().await;
        let executions = self.space_executions(&space.id).await?;
        ensure!(
            !executions.iter().any(|running| running.id == *execution),
            "selected execution is active or unknown; stop or reconcile it first"
        );
        let (run, execution) = (self.claims.run().clone(), execution.clone());
        let records = self.records.clone();
        let (agent, commands, held, follow_ups) = (self.store)
            .write(move |tx| {
                let saved = rows::of_space(&tx.state(), &space.id);
                let chosen = saved.iter().find(|entry| entry.execution == execution);
                let Some(chosen) = chosen.filter(|entry| entry.kind() != SavedKind::Command) else {
                    bail!(
                        "{} has no stopped agent or last session {execution}",
                        space.name
                    );
                };
                let agent = rows::claim(tx, &run, &chosen.execution)?;
                let commands = (saved.iter())
                    .filter(|entry| entry.kind() == SavedKind::Command && !entry.claimed)
                    .map(|command| rows::claim(tx, &run, &command.execution))
                    .collect::<Result<Vec<_>>>()?;
                let taken = std::iter::once(&agent).chain(&commands);
                let executions: Vec<_> = taken.map(|entry| entry.execution.clone()).collect();
                let held = rows::claims_in_any(&tx.state(), &executions);
                let continued = continue_review(tx, &*records, &space.id)?;
                Ok((agent, commands, held, continued))
            })
            .await?;
        self.claimants.hold(held, claimant);
        self.follow_up(daemon, follow_ups).await;
        let agent = match agent.value {
            SavedValue::Stopped(record) => {
                record.into_last_session(agent.execution, Some(agent.saved_at))
            }
            SavedValue::LastSession(last) => *last,
            SavedValue::Command(_) => bail!("execution {} saved a command", agent.execution),
        };
        let commands = commands.into_iter().filter_map(command).collect();
        Ok(ClaimedSaved { agent, commands })
    }

    /// Release what a restore claimed of `executions` in the existing space
    /// `selector` names, once it did not start.
    pub async fn release_saved(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        executions: &[ExecutionId],
    ) -> Result<()> {
        let space = daemon.spaces().space(selector).await?;
        let executions = executions.to_vec();
        let held = rows::claims_in(&self.store.state(), &space.id, &executions);
        self.release_claims(held).await
    }

    /// Release the claim a restore of the agent `execution`, which the
    /// daemon tracks itself, holds on what it saved.
    pub async fn release_tracked(&self, execution: &ExecutionId) -> Result<()> {
        let held = rows::claim_of(&self.store.state(), execution);
        self.release_claims(held).await
    }

    /// Release the claims on saved work whose claimant's process ended, as
    /// its file lock once ended with it. A claim it cannot tell about stays.
    pub(crate) async fn release_abandoned_claims(&self) {
        let abandoned = self.claimants.abandoned();
        if let Err(error) = self.release_claims(abandoned).await {
            crate::log!("claims of ended restores not released: {error:#}");
        }
    }

    /// Release `held` through the claims' release, which tries a release
    /// the store refuses again, as `docs/design/daemon.md#claims` says.
    async fn release_claims(&self, held: impl IntoIterator<Item = ClaimId>) -> Result<()> {
        // Each claim's release goes on to retry on its own, so one that
        // fails holds back none of the others.
        let mut failed = None;
        for claim in held {
            if let Err(error) = self.claims.release_recorded(claim).await {
                failed.get_or_insert(error);
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// Take those of the stopped `commands` of `space` that no restore
    /// holds, which go to the user rather than to a restored agent, each as
    /// its arguments: the daemon forgets them.
    pub async fn take_commands(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
        commands: &[SavedCommand],
    ) -> Result<Vec<Vec<String>>> {
        self.release_abandoned_claims().await;
        let space = space.clone();
        let wanted: Vec<ExecutionId> = commands.iter().map(|command| command.id.clone()).collect();
        (self.write_saved(daemon, move |tx| {
            let mut taken = Vec::new();
            for execution in &wanted {
                let Some(entry) = rows::of_execution_in(&tx.state(), &space, execution) else {
                    continue;
                };
                if let (SavedValue::Command(argv), false) = (entry.value, entry.claimed) {
                    taken.push((execution.clone(), argv));
                }
            }
            let ids: Vec<_> = taken
                .iter()
                .map(|(execution, _)| execution.clone())
                .collect();
            let follow_ups = rows::forget(tx, &space, &ids)?;
            Ok((
                taken.into_iter().map(|(_, argv)| argv).collect(),
                follow_ups,
            ))
        }))
        .await
    }

    /// Take those of the stopped commands of `executions` in the existing
    /// space `selector` names that no restore holds, for a resume without an
    /// agent to report them to its user once: the daemon forgets them.
    pub async fn take_stopped_commands(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        executions: &[ExecutionId],
    ) -> Result<Vec<SavedCommand>> {
        let space = daemon.spaces().space(selector).await?;
        self.release_abandoned_claims().await;
        let wanted = executions.to_vec();
        (self.write_saved(daemon, move |tx| {
            let commands: Vec<SavedEntry> = (rows::of_space(&tx.state(), &space.id).into_iter())
                .filter(|entry| entry.kind() == SavedKind::Command && !entry.claimed)
                .filter(|entry| wanted.contains(&entry.execution))
                .collect();
            let taken: Vec<_> = commands
                .iter()
                .map(|entry| entry.execution.clone())
                .collect();
            let follow_ups: FollowUps = rows::forget(tx, &space.id, &taken)?;
            Ok((
                commands.into_iter().filter_map(command).collect(),
                follow_ups,
            ))
        }))
        .await
    }
}

/// The stopped command `entry` saved, if it saved one.
fn command(entry: SavedEntry) -> Option<SavedCommand> {
    match entry.value {
        SavedValue::Command(argv) => Some(SavedCommand {
            id: entry.execution,
            argv,
        }),
        _ => None,
    }
}

/// The process that holds each of this daemon run's claims on saved work.
/// Startup releases the claims of earlier runs, so memory keeps the
/// claimants.
#[derive(Default)]
pub struct Claimants(Mutex<HashMap<ClaimId, Identity>>);

impl Claimants {
    fn hold(&self, claims: Vec<ClaimId>, claimant: Identity) {
        let mut held = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        held.extend(claims.into_iter().map(|claim| (claim, claimant.clone())));
    }

    /// Take the claims whose claimant's process ended.
    fn abandoned(&self) -> Vec<ClaimId> {
        let mut held = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let ended: Vec<ClaimId> = (held.iter())
            .filter(|(_, claimant)| {
                matches!(shoal_core::process::identity::alive(claimant), Ok(false))
            })
            .map(|(claim, _)| *claim)
            .collect();
        for claim in &ended {
            held.remove(claim);
        }
        ended
    }
}

#[cfg(test)]
mod tests;
