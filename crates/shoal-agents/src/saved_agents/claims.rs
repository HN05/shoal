//! Claims on saved agents and stopped commands that a restore run outside
//! the daemon takes, so only one restore takes each. The store records each
//! claim with the row it holds, as `docs/design/daemon.md#claims` says. A
//! claim lasts until the restored agent's start forgets what it took, the
//! restore releases it, or the daemon starts.
use anyhow::{Result, bail, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::saved::{ClaimedSaved, SavedCommand};
use shoal_protocol::space_names::SpaceSelector;

use super::rows;
use crate::Agents;
use crate::daemon::Daemon;
use crate::execution::recovery::{RecordExt as _, SavedEntry, SavedKind, SavedValue};
use crate::follow_ups::FollowUps;

impl Agents {
    /// Claim, for a restore its caller runs, the saved agent or last session
    /// of `execution` in the existing space `selector` names, with the
    /// stopped commands no other restore holds, which its agent is told of.
    /// Refuses one that a restore holds or whose execution is still
    /// recorded.
    pub async fn claim_saved(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        execution: &ExecutionId,
    ) -> Result<ClaimedSaved> {
        let space = daemon.spaces().space(selector).await?;
        let executions = self.space_executions(&space.id).await?;
        ensure!(
            !executions.iter().any(|running| running.id == *execution),
            "selected execution is active or unknown; stop or reconcile it first"
        );
        let (run, execution) = (self.claims.run().clone(), execution.clone());
        let (agent, commands) = (self.store)
            .write(move |tx| {
                let saved = rows::of_space(tx, &space.id)?;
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
                Ok((agent, commands))
            })
            .await?;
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
        daemon.spaces().space(selector).await?;
        let executions = executions.to_vec();
        (self.write_saved(move |tx| Ok(((), rows::release(tx, &executions)?)))).await
    }

    /// Take those of the stopped `commands` that no restore holds, which go
    /// to the user rather than to a restored agent, each as its arguments:
    /// the daemon forgets them.
    pub async fn take_commands(&self, commands: &[SavedCommand]) -> Result<Vec<Vec<String>>> {
        let wanted: Vec<ExecutionId> = commands.iter().map(|command| command.id.clone()).collect();
        (self.write_saved(move |tx| {
            let mut taken = Vec::new();
            for execution in &wanted {
                let Some((_, entry)) = rows::of_execution(tx, execution)? else {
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
            let follow_ups = rows::forget(tx, &ids)?;
            Ok((
                taken.into_iter().map(|(_, argv)| argv).collect(),
                follow_ups,
            ))
        }))
        .await
    }

    /// Take the stopped commands of the existing space `selector` names that
    /// no restore holds, for a resume without an agent to report them to its
    /// user once: the daemon forgets them.
    pub async fn take_stopped_commands(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<Vec<SavedCommand>> {
        let space = daemon.spaces().space(selector).await?;
        (self.write_saved(move |tx| {
            let commands: Vec<SavedEntry> = (rows::of_space(tx, &space.id)?.into_iter())
                .filter(|entry| entry.kind() == SavedKind::Command && !entry.claimed)
                .collect();
            let taken: Vec<_> = commands
                .iter()
                .map(|entry| entry.execution.clone())
                .collect();
            let follow_ups: FollowUps = rows::forget(tx, &taken)?;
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
