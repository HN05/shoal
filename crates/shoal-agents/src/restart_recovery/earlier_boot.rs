//! Executions whose processes ran in an earlier boot have ended, since a
//! restart of the machine ends every process. The daemon forgets them and
//! saves each agent among them as a shutdown's stop saves it, so its restore
//! waits in the agent queue: its machine went down without the user choosing
//! it.
use crate::process::identity::IdentityExt;
use anyhow::Result;

use crate::Agents;
use crate::daemon::Daemon;
use crate::execution::recovery::{Record, RecordExt as _, Restorer, SavedValue, Stage};
use crate::follow_ups::FollowUps;
use crate::log;
use crate::model::Execution;
use crate::saved_agents::rows::{self, Restore};
use crate::saved_agents::sessions;
use crate::state::ExecutionState;
use crate::terminal::detached_start_environment;
use crate::time::UnixTime;
use shoal_core::env::Environment;
use shoal_daemon_base::events::{AgentEvent, EventKind};
use shoal_protocol::agent_ends::EndCause;

impl Agents {
    /// Forget the unknown executions of an earlier boot.
    pub async fn forget_earlier_boot(&self, daemon: &dyn Daemon) -> Result<()> {
        let ended = self
            .store
            .read(|db| {
                let mut executions = shoal_store::all_executions(db.state())?;
                executions.retain(|execution| {
                    execution.state == ExecutionState::Unknown && ran_in_earlier_boot(execution)
                });
                Ok(executions)
            })
            .await?;
        for execution in ended {
            self.save_ended_agent(&execution).await?;
            self.forget_execution(daemon, &execution.id).await?;
            log!("forgot execution {} of an earlier boot", execution.id);
        }
        Ok(())
    }

    /// Save the agent of `execution`, which its machine going down ended, as
    /// [`save_ended`] saves it. A record a stop, or an interrupted pass, left
    /// half done is saved so too, as is one a waiting wrapper was to
    /// restore; a finished stop's, and a last session, stay.
    async fn save_ended_agent(&self, execution: &Execution) -> Result<()> {
        let unsaved = self
            .unsaved_agent_record(execution, &EndCause::MachineDown)
            .await?;
        let (space, id) = (execution.space_id.clone(), execution.id.clone());
        let place = execution.origin.clone();
        let inherited = self.config.inherited().clone();
        let saved = self.write_saved(move |tx| {
            let record = match rows::of_execution(&tx.state(), &id) {
                Some((_, entry)) => match entry.value {
                    SavedValue::Stopped(record)
                        if record.stage == Some(Stage::Stopping)
                            || entry.restorer == Restorer::Wrapper =>
                    {
                        *record
                    }
                    _ => return Ok((None, FollowUps::default())),
                },
                None => match unsaved {
                    Some(record) => record,
                    None => return Ok((None, FollowUps::default())),
                },
            };
            let stopped = (record.agent.clone(), record.mode.clone());
            let ended = save_ended(tx, (&space, &id), (place, &inherited), record, true)?;
            Ok((Some(stopped), ended))
        });
        if let Some((agent, mode)) = saved.await? {
            self.record_machine_down(execution, agent, mode).await;
        }
        Ok(())
    }

    /// Record that its machine going down stopped `agent`, which `execution`
    /// ran in `mode`.
    async fn record_machine_down(
        &self,
        execution: &Execution,
        agent: crate::agent::Agent,
        mode: crate::config::modes::ModeName,
    ) {
        let stopped = AgentEvent {
            name: agent,
            execution_id: Some(execution.id.clone()),
            mode: Some(mode),
            exit_code: None,
            oom_kills: 0,
            source: None,
            cause: Some(EndCause::MachineDown),
        };
        let kind = EventKind::AgentStopped;
        let space = &execution.space_id;
        shoal_daemon_base::events::record_agent(&self.store, space, kind, stopped).await;
    }

    /// The record of the agent `execution` ran, at the turn it last reported
    /// and in its terminal host's place, as a stop for `cause` it has yet
    /// to finish; none for an execution that ran no agent.
    pub(super) async fn unsaved_agent_record(
        &self,
        execution: &Execution,
        cause: &EndCause,
    ) -> Result<Option<Record>> {
        let id = execution.id.clone();
        let agent = self
            .store
            .read(move |db| Ok(crate::executions::execution_agent(db.state(), &id)))
            .await?;
        let Some(name) = agent else {
            return Ok(None);
        };
        let agent = shoal_protocol::executions::TrackedAgent {
            name,
            model: execution.model.clone(),
            mode: (execution.mode.clone()).unwrap_or(crate::config::modes::ModeName::DEFAULT),
            narrowing: execution.narrowing,
            new_session: false,
        };
        let place = execution.origin.clone();
        Ok(Some(Record {
            turn: self.reported_turn(&execution.id).await,
            ..Record::new(&agent, Some(cause), Stage::Stopping, place)
        }))
    }
}

/// Save `record`, of the agent execution `id` ran in `space`, which ended
/// without a stop that restores it, stopped in the place it ran, else
/// `place`. When it `queues`, as one its machine going down ended, it is
/// saved as a shutdown's stop saves it, with a request for the agent queue
/// to restore it from a terminal that inherited `inherited`, unless no
/// session to resume is known. Otherwise, as for one whose wrapper ended
/// unreported, perhaps as its user quit it, it waits for `shoal resume`.
pub(super) fn save_ended(
    tx: &shoal_store::Write<'_>,
    (space, id): (
        &shoal_ids::space_ids::SpaceId,
        &shoal_ids::execution_ids::ExecutionId,
    ),
    (place, inherited): (Option<shoal_protocol::sessions::Origin>, &Environment),
    record: Record,
    queues: bool,
) -> Result<FollowUps> {
    let record = Record {
        origin: record.origin.or(place),
        stage: Some(Stage::Stopped),
        ..record
    };
    let resumable =
        record.session.is_some() || (sessions::continued(&tx.state(), id).session).is_some();
    let restore = match queues && resumable {
        true => Restore::Queue(detached_start_environment(
            record.origin.as_ref(),
            inherited,
        )),
        false => Restore::User,
    };
    rows::save_agent(tx, (space, id), record, Some(restore), UnixTime::now())
}

/// Whether the execution's wrapper, and its child when recorded, ran in an
/// earlier boot. One without a recorded wrapper may have run in this one.
fn ran_in_earlier_boot(execution: &Execution) -> bool {
    execution
        .wrapper
        .as_ref()
        .is_some_and(|wrapper| wrapper.of_earlier_boot())
        && execution
            .child
            .as_ref()
            .is_none_or(|child| child.of_earlier_boot())
}
