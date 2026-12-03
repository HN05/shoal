//! The writers that save a stopped agent, a last session or a stopped
//! command.
use std::collections::BTreeMap;

use anyhow::Result;
use shoal_daemon_base::signals::Wake;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::{LastSession, Record, Restorer};
use shoal_protocol::processes::Identity;
use shoal_protocol::time::UnixTime;
use shoal_store::Write;
use shoal_store::records::Json;

use super::{SavedLifecycle, insert, moved, read, saved_stage, space_exists, update};
use crate::execution::recovery::SavedStage;
use crate::follow_ups::FollowUps;
use crate::saved_agents::stored::{AgentDetails, SavedDetails, SavedWorkRecord};

/// What brings a saved agent back besides `shoal resume`, with what it
/// needs to.
#[derive(Debug, Clone)]
pub enum Restore {
    User,
    /// This waiting wrapper.
    Wrapper(Identity),
    /// The agent queue, which starts it with these variables of its
    /// terminal host.
    Queue(BTreeMap<String, String>),
}

/// Save `record`, the agent `execution` ran in `space`, `at`, over what it
/// saved before, which keeps the fields `record` leaves out and the stage
/// it reached. `restore`, when given, says what brings it back; otherwise it
/// keeps what did before. Its session is the one `carried` gives when the
/// record names none.
pub fn save_agent(
    tx: &Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    record: Record,
    restore: Option<Restore>,
    at: UnixTime,
) -> Result<FollowUps> {
    if !space_exists(tx, space)? {
        return Ok(FollowUps::default());
    }
    let record = match record.session {
        Some(_) => record,
        None => crate::saved_agents::sessions::continued(tx, execution)?.kept_in(record),
    };
    let stage = saved_stage(record.stage);
    let mut details = AgentDetails::of_record(record, at);
    let earlier = read(tx, execution)?;
    let mut restorer = Restorer::User;
    if let Some(earlier) = &earlier {
        restorer = earlier.restorer;
        if let Some(saved) = earlier.agent() {
            details = details.over(saved);
        }
    }
    if let Some(restore) = restore {
        restorer = applied(&mut details, restore);
    }
    let record = Json::<SavedWorkRecord>::new(SavedDetails::Agent(Box::new(details)));
    match earlier {
        Some(earlier) if matches!(earlier.stage, SavedStage::Stopping | SavedStage::Stopped) => {
            update(tx, execution, restorer, &record)?;
            if (earlier.stage, stage) == (SavedStage::Stopping, SavedStage::Stopped) {
                moved(
                    SavedLifecycle::transition(
                        tx,
                        execution,
                        &[SavedStage::Stopping],
                        SavedStage::Stopped,
                    )?,
                    execution,
                )?;
            }
        }
        earlier => {
            if earlier.is_some() {
                tx.execute("DELETE FROM saved_work WHERE execution_id=?1", [execution])?;
            }
            insert(tx, (space, execution), stage, restorer, &record)?;
        }
    }
    Ok(FollowUps::wake(Wake::Agents))
}

/// Apply `restore` to `details`, returning the restorer it names.
pub(super) fn applied(details: &mut AgentDetails, restore: Restore) -> Restorer {
    match restore {
        Restore::User => Restorer::User,
        Restore::Wrapper(wrapper) => {
            details.waiting = Some(wrapper);
            Restorer::Wrapper
        }
        Restore::Queue(environment) => {
            details.environment = environment;
            Restorer::Queue
        }
    }
}

/// Save `last`, a last session of `space`, `at`, replacing what its
/// execution saved before.
pub fn save_last_session(
    tx: &Write<'_>,
    space: &SpaceId,
    last: LastSession,
    at: UnixTime,
) -> Result<FollowUps> {
    if !space_exists(tx, space)? {
        return Ok(FollowUps::default());
    }
    let execution = last.execution.clone();
    let details = AgentDetails::of_last_session(last, at);
    let record = Json::<SavedWorkRecord>::new(SavedDetails::Agent(Box::new(details)));
    tx.execute("DELETE FROM saved_work WHERE execution_id=?1", [&execution])?;
    insert(
        tx,
        (space, &execution),
        SavedStage::LastSession,
        Restorer::User,
        &record,
    )?;
    Ok(FollowUps::wake(Wake::Agents))
}

/// Save the command `argv`, which a pause stopped as `execution` in
/// `space`, `at`.
pub fn save_command(
    tx: &Write<'_>,
    (space, execution): (&SpaceId, &ExecutionId),
    argv: Vec<String>,
    at: UnixTime,
) -> Result<FollowUps> {
    if !space_exists(tx, space)? {
        return Ok(FollowUps::default());
    }
    let record = Json::<SavedWorkRecord>::new(SavedDetails::Command { argv, saved_at: at });
    tx.execute("DELETE FROM saved_work WHERE execution_id=?1", [execution])?;
    insert(
        tx,
        (space, execution),
        SavedStage::Command,
        Restorer::User,
        &record,
    )?;
    Ok(FollowUps::wake(Wake::Agents))
}
