//! What tests save as spaces' saved agents and read back, through the
//! writers and reads the daemon uses.
use std::collections::BTreeMap;

use anyhow::Result;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

use super::rows::{self, Restore};
use super::sessions;
use crate::Agents;
use crate::execution::recovery::{LastSession, Record, SavedValue};

impl Agents {
    /// Save `record` as what `execution` saved in `space`, restored by what
    /// `restore` names, else as before.
    pub async fn seed_saved_record(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
        execution: &ExecutionId,
        record: Record,
        restore: Option<Restore>,
    ) -> Result<()> {
        let (space, execution) = (space.clone(), execution.clone());
        (self.write_saved(daemon, move |tx| {
            let key = (&space, &execution);
            Ok((
                (),
                rows::save_agent(tx, key, record, restore, UnixTime::now())?,
            ))
        }))
        .await
    }

    /// Save `agent`, which runs as `execution` in `space`, as a stop saves
    /// it before it is delivered.
    pub async fn seed_stopping(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
        execution: &ExecutionId,
        agent: &shoal_protocol::executions::TrackedAgent,
    ) -> Result<()> {
        use crate::execution::recovery::{RecordExt as _, Stage};
        let record = Record::new(agent, None, Stage::Stopping, None);
        self.seed_saved_record(daemon, space, execution, record, None)
            .await
    }

    /// Save `agent`, which exited on its own as `execution` in `space`, as a
    /// last session.
    pub async fn seed_exited(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
        execution: &ExecutionId,
        agent: &shoal_protocol::executions::TrackedAgent,
    ) -> Result<()> {
        let last = LastSession {
            execution: execution.clone(),
            agent: agent.name.normalized(),
            session: None,
            moved: false,
            copied: None,
            converted: false,
            handoff: None,
            origin: None,
            stop: None,
            turn: None,
            model: agent.model.clone(),
            mode: agent.mode.clone(),
            narrowing: agent.narrowing,
        };
        self.save_last_session(daemon, space, last).await
    }

    /// Save the record `json`, as a stop's file kept it, as what
    /// `execution` saved in `space`.
    pub async fn seed_saved_json(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
        execution: &ExecutionId,
        json: &str,
    ) -> Result<()> {
        let record: Record = serde_json::from_str(json)?;
        let restore = record.waiting.clone().map(Restore::Wrapper);
        self.seed_saved_record(daemon, space, execution, record, restore)
            .await
    }

    /// Have the agent queue restore the agent stopped as `execution` with
    /// `environment`.
    pub async fn seed_restore_request(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        execution: &ExecutionId,
        environment: BTreeMap<String, String>,
    ) -> Result<()> {
        let execution = execution.clone();
        (self.write_saved(daemon, move |tx| {
            rows::request_restore(tx, &execution, environment)
        }))
        .await?;
        Ok(())
    }

    /// Save the command `argv`, which a pause stopped as `execution`.
    pub async fn seed_stopped_command(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
        execution: &ExecutionId,
        argv: &[&str],
    ) -> Result<()> {
        let argv = argv.iter().map(|arg| (*arg).to_owned()).collect();
        let report = shoal_ids::report_ids::ReportId::generate();
        self.save_stopped_command(daemon, space, execution, (argv, report))
            .await
    }

    /// Record `session` as the one the hooks of the agent `execution` runs
    /// in `space` reported.
    pub async fn seed_reported_session(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &SpaceId,
        execution: &ExecutionId,
        session: &str,
    ) -> Result<()> {
        let (space, execution) = (space.clone(), execution.clone());
        let session = AgentSessionId::from(session);
        (self.write_saved(daemon, move |tx| {
            sessions::report(tx, (&space, &execution), &session)?;
            Ok(((), crate::follow_ups::FollowUps::default()))
        }))
        .await
    }

    /// Keep, for the agent `execution` of the space `space_id`, what the
    /// saved agent of the executions `restored_from` it restores carries, as
    /// the start of a restore does.
    pub async fn carry_restored_session(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space_id: &SpaceId,
        execution: &ExecutionId,
        restored_from: &[ExecutionId],
    ) -> Result<()> {
        let (space, restoring) = (space_id.clone(), execution.clone());
        let restored_from = restored_from.to_vec();
        (self.write_saved(daemon, move |tx| {
            let key = (&space, &restoring);
            super::sessions::carry_restored(tx, key, &restored_from)?;
            Ok(((), crate::follow_ups::FollowUps::default()))
        }))
        .await
    }

    /// Claim what `execution` saved, as a restore does before its agent
    /// starts.
    pub async fn claim_saved_for_test(&self, execution: &ExecutionId) -> Result<()> {
        let (run, execution) = (self.claims.run().clone(), execution.clone());
        (self.store)
            .write(move |tx| rows::claim(tx, &run, &execution).map(drop))
            .await
    }

    /// Forget what `executions` saved, as a restore that took it does.
    pub async fn forget_saved_for_test(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        executions: &[ExecutionId],
    ) -> Result<()> {
        let executions = executions.to_vec();
        (self.write_saved(daemon, move |tx| {
            let mut follow_ups = crate::follow_ups::FollowUps::default();
            for execution in &executions {
                follow_ups = follow_ups.and(rows::forget_tracked(tx, execution)?);
            }
            Ok(((), follow_ups))
        }))
        .await
    }

    /// The record of the agent stopped as `execution`, if it saved one.
    pub async fn saved_record(&self, execution: &ExecutionId) -> Option<Record> {
        match self.saved_of(execution).await.unwrap()?.1.value {
            SavedValue::Stopped(record) => Some(*record),
            _ => None,
        }
    }

    /// The last session `execution` kept, if it kept one.
    pub async fn saved_last_session(&self, execution: &ExecutionId) -> Option<LastSession> {
        match self.saved_of(execution).await.unwrap()?.1.value {
            SavedValue::LastSession(last) => Some(*last),
            _ => None,
        }
    }

    /// Whether the space keeps a stopped agent or command, which is
    /// unfinished work.
    pub async fn saved_pending(&self, space: &SpaceId) -> bool {
        let saved = self.saved(space).await.unwrap();
        crate::execution::recovery::pending_except(&saved, |_| false)
    }

    /// The restores the space's stopped agents ask the agent queue for, by
    /// execution, with the variables each starts with.
    pub async fn restore_requests_of(
        &self,
        space: &SpaceId,
    ) -> Vec<(ExecutionId, BTreeMap<String, String>)> {
        rows::restore_requests(&self.store.state(), space)
    }
}

/// The schemas whose records the seeds of a daemon's store write.
const SCHEMAS: shoal_store::Schemas = &[&crate::SCHEMA];

/// Save the record `json`, as a stop's file kept it, as what `execution`
/// saved in `space`, in the store of a stopped daemon that `db` opened, as
/// a test of the binary does: a running daemon keeps the records it loaded.
pub fn saved_json_into(
    db: &mut rusqlite::Connection,
    space: &SpaceId,
    execution: &ExecutionId,
    json: &str,
) -> Result<()> {
    let record: Record = serde_json::from_str(json)?;
    let restore = record.waiting.clone().map(Restore::Wrapper);
    let tx = shoal_store::test_support::write_with(db, SCHEMAS)?;
    let follow_ups = rows::save_agent(&tx, (space, execution), record, restore, UnixTime::now())?;
    drop(follow_ups);
    tx.commit()
}

/// Save the last session `json`, as an agent's exit kept it, in `space`, in
/// the store of a stopped daemon that `db` opened.
pub fn last_session_into(db: &mut rusqlite::Connection, space: &SpaceId, json: &str) -> Result<()> {
    let last: LastSession = serde_json::from_str(json)?;
    let tx = shoal_store::test_support::write_with(db, SCHEMAS)?;
    drop(rows::save_last_session(&tx, space, last, UnixTime::now())?);
    tx.commit()
}

/// What `space` keeps saved in the store a running daemon serves, which
/// `db` opened.
pub fn saved_in(
    db: &rusqlite::Connection,
    space: &SpaceId,
) -> Result<Vec<crate::execution::recovery::SavedEntry>> {
    let read = shoal_store::test_support::read_with(db, SCHEMAS)?;
    Ok(rows::of_space(read.state(), space))
}

/// Forget what `execution` saved, in the store of a stopped daemon that
/// `db` opened.
pub fn forget_in(db: &mut rusqlite::Connection, execution: &ExecutionId) -> Result<()> {
    let tx = shoal_store::test_support::write_with(db, SCHEMAS)?;
    drop(rows::forget_tracked(&tx, execution)?);
    tx.commit()
}

/// Save `argv` as the command `execution` ran in `space` when a stop ended
/// it, in the store of a stopped daemon that `db` opened.
pub fn command_into(
    db: &mut rusqlite::Connection,
    space: &SpaceId,
    execution: &ExecutionId,
    argv: &[&str],
) -> Result<()> {
    let argv = argv.iter().map(|arg| (*arg).to_owned()).collect();
    let tx = shoal_store::test_support::write_with(db, SCHEMAS)?;
    drop(rows::save_command(
        &tx,
        (space, execution),
        argv,
        UnixTime::now(),
    )?);
    tx.commit()
}
