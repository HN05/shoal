use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Mutex,
};

use anyhow::{Context as _, Result};
use shoal_daemon_base::log;
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::{agent::Agent, env::Environment, model::Space, transcripts::SpaceSessions};
use shoal_store::Store;
use shoal_time::UnixTime;
use tokio::sync::Notify;

use crate::{
    daemon::Daemon,
    entries,
    files::{Advanced, SessionFiles},
    history,
    located::{self, Copied, Located},
    plan::{self, Cause, Ran},
    positions::{self, Position},
    reading::{Counted, Response},
    source::Source,
};

/// The usage subsystem's service: it reads the sessions of a space's agents when it
/// is asked to, one reading after another, and records their responses.
pub struct Meter {
    store: Store,
    /// Where the tools keep their sessions' files without a configured
    /// place: under `home`, or where `inherited`, the daemon's
    /// environment, says.
    home: PathBuf,
    inherited: Environment,
    asked: Mutex<VecDeque<Asked>>,
    arrived: Notify,
}

/// A reading a space's agent asked for.
#[derive(Debug)]
struct Asked {
    space: SpaceId,
    cause: Cause,
}

/// What the readings keep in memory between them. Losing it loses no
/// record: a reading without it reads each session from its start, and the
/// responses the store recorded count again.
#[derive(Default)]
struct Readings {
    counted: Counted,
    /// The spaces whose recorded responses `counted` holds.
    loaded: HashSet<SpaceId>,
    sessions: HashMap<(SpaceId, AgentSessionId), SessionFiles>,
}

impl Meter {
    pub fn new(store: Store, home: PathBuf, inherited: Environment) -> Self {
        Self {
            store,
            home,
            inherited,
            asked: Mutex::new(VecDeque::new()),
            arrived: Notify::new(),
        }
    }

    /// Record the usage of the sessions of the space `space` once the turn
    /// of its agent `execution` runs ended at `ended`; without an
    /// execution, of its current agent.
    pub fn turn_ended(&self, space: SpaceId, execution: Option<ExecutionId>, ended: UnixTime) {
        self.ask(space, Cause::TurnEnded { execution, ended });
    }

    /// Record the rest of the usage of the sessions the agent `execution`
    /// ran in the space `space`, once it ended, `session` among them where
    /// its end read the session it ran.
    pub fn exited(
        &self,
        space: SpaceId,
        execution: ExecutionId,
        session: Option<(Agent, AgentSessionId)>,
    ) {
        let ran = session.map(|(agent, session)| Ran { agent, session });
        self.ask(space, Cause::Exited { execution, ran });
    }

    fn ask(&self, space: SpaceId, cause: Cause) {
        lock(&self.asked).push_back(Asked { space, cause });
        self.arrived.notify_one();
    }

    /// Reads what an earlier daemon left unread of each space's sessions,
    /// then each reading asked for, in turn, until dropped.
    pub async fn run(&self, daemon: &dyn Daemon) {
        match daemon.spaces().present_spaces().await {
            Ok(spaces) => (spaces.into_iter()).for_each(|space| self.ask(space, Cause::Started)),
            Err(error) => log!("usage: spaces to read not listed: {error:#}"),
        }
        let mut readings = Readings::default();
        loop {
            self.read_asked(daemon, &mut readings).await;
            self.arrived.notified().await;
        }
    }

    /// Take each reading asked for so far, in turn.
    async fn read_asked(&self, daemon: &dyn Daemon, readings: &mut Readings) {
        let asked: Vec<Asked> = lock(&self.asked).drain(..).collect();
        for asked in asked {
            if let Err(error) = self.read_space(daemon, readings, &asked).await {
                log!("usage of space {} not recorded: {error:#}", asked.space);
            }
        }
    }

    /// Record the usage of the sessions of the space `asked` names that
    /// its cause reads.
    async fn read_space(
        &self,
        daemon: &dyn Daemon,
        readings: &mut Readings,
        asked: &Asked,
    ) -> Result<()> {
        self.count_recorded(daemon, readings).await?;
        let Some(space) = daemon.spaces().find_space(&asked.space).await? else {
            readings
                .sessions
                .retain(|(space, _), _| *space != asked.space);
            return Ok(());
        };
        let sessions = self.sessions(daemon, &space, &asked.cause).await?;
        let copied = copied(daemon, &space).await?;
        for located in self.locate(&space.id, sessions).await? {
            (self.read_session(readings, &space.id, located, &asked.cause, &copied)).await?;
        }
        self.finish_unreported(readings, &space.id, &asked.cause)
            .await
    }

    /// Count the responses each space this machine has recorded, once for
    /// each space.
    async fn count_recorded(&self, daemon: &dyn Daemon, readings: &mut Readings) -> Result<()> {
        for space in daemon.spaces().present_spaces().await? {
            if readings.loaded.contains(&space) {
                continue;
            }
            let id = space.clone();
            let recorded = (self.store)
                .read_log(move |db| history::responses(db, &id))
                .await?;
            readings.counted.extend(recorded);
            readings.loaded.insert(space);
        }
        Ok(())
    }

    /// The sessions of `space` that a reading `cause` asks for may take:
    /// those the space reports, and the one an ended agent ran that the
    /// space forgot.
    async fn sessions(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        cause: &Cause,
    ) -> Result<SpaceSessions> {
        let mut sessions = daemon.spaces().space_sessions(&space.id).await?;
        if let Some(exited) = plan::unlisted_exit(cause, &sessions.sessions) {
            if !sessions.integrations.contains_key(&exited.agent) {
                let integration = daemon.settings().integration(space, &exited.agent).await?;
                sessions
                    .integrations
                    .insert(exited.agent.clone(), integration);
            }
            sessions.sessions.push(exited);
        }
        (sessions.sessions).retain(|session| plan::concerns(cause, session));
        Ok(sessions)
    }

    /// The sessions of `sessions`, of the space `space`, whose files this
    /// machine has.
    async fn locate(&self, space: &SpaceId, sessions: SpaceSessions) -> Result<Vec<Located>> {
        let state = self.store.state();
        let recorded = (sessions.sessions.iter())
            .filter_map(|reported| {
                let position = positions::of(&state, space, &reported.session)?;
                Some((reported.session.clone(), position.files))
            })
            .collect();
        let (home, inherited) = (self.home.clone(), self.inherited.clone());
        let located = tokio::task::spawn_blocking(move || {
            located::locate((&home, &inherited), &sessions, recorded)
        });
        located.await.context("look for the sessions' files")?
    }

    /// Record the responses of `located`, a session of the space `space`,
    /// that a reading `cause` asks for completes, with where its reading
    /// ended. Its records copy in `copied`.
    async fn read_session(
        &self,
        readings: &mut Readings,
        space: &SpaceId,
        located: Located,
        cause: &Cause,
        copied: &Copied,
    ) -> Result<()> {
        let key = (space.clone(), located.reported.session.clone());
        let unread = plan::unread(&located.sizes, &located.recorded);
        let Some(step) = plan::step(cause, &located.reported, unread) else {
            return Ok(());
        };
        let source = located.source(copied);
        let reading = match readings.sessions.remove(&key) {
            Some(mut reading) => {
                reading.renew(located.found, source);
                reading
            }
            None => located.into_reading(source),
        };
        let advance = move |counted: &mut Counted| reading.advance(step, counted);
        self.take_step(readings, key, advance).await
    }

    /// Record the responses that a reading `cause` asks for completes of
    /// the sessions of the space `space` that it keeps in memory but the
    /// space no longer reports.
    async fn finish_unreported(
        &self,
        readings: &mut Readings,
        space: &SpaceId,
        cause: &Cause,
    ) -> Result<()> {
        let unreported: Vec<_> = (readings.sessions.iter())
            .filter(|((of, _), _)| of == space)
            .filter_map(|(key, reading)| {
                let step = plan::unreported_step(cause, &reading.source.execution)?;
                Some((key.clone(), step))
            })
            .collect();
        for (key, step) in unreported {
            let Some(mut reading) = readings.sessions.remove(&key) else {
                continue;
            };
            let advance = move |counted: &mut Counted| {
                reading.relist()?;
                reading.advance(step, counted)
            };
            self.take_step(readings, key, advance).await?;
        }
        Ok(())
    }

    /// Record the responses that `advance`, a step of the reading of the
    /// session `key` names, completes, with where it ended, and keep the
    /// reading unless it finished.
    async fn take_step(
        &self,
        readings: &mut Readings,
        key: (SpaceId, AgentSessionId),
        advance: impl FnOnce(&mut Counted) -> Result<Advanced> + Send + 'static,
    ) -> Result<()> {
        let read = async {
            let advanced = on_pool(&mut readings.counted, advance).await?;
            let position = Position {
                space: key.0.clone(),
                session: key.1.clone(),
                files: advanced.ends,
            };
            (self.record(&advanced.source, advanced.responses, position)).await?;
            anyhow::Ok(advanced.reading)
        };
        match read.await {
            Ok(reading) => {
                readings
                    .sessions
                    .extend(reading.map(|reading| (key, reading)));
                Ok(())
            }
            // It may have counted responses it did not record.
            Err(error) => {
                *readings = Readings::default();
                Err(error)
            }
        }
    }

    /// Record `responses`, whose records hold `source`, with `position`,
    /// where the reading that completed them ended.
    async fn record(
        &self,
        source: &Source,
        responses: Vec<Response>,
        position: Position,
    ) -> Result<()> {
        let now = UnixTime::now();
        let made: Vec<_> = (responses.into_iter())
            .map(|response| source.record(response, now))
            .collect();
        (self.store)
            .write(move |tx| {
                entries::append(tx, &position.space, &made)?;
                positions::record(tx, position);
                Ok(())
            })
            .await
    }
}

/// What `advance`, a step of a reading, returns, run on the blocking pool
/// with `counted`.
async fn on_pool(
    counted: &mut Counted,
    advance: impl FnOnce(&mut Counted) -> Result<Advanced> + Send + 'static,
) -> Result<Advanced> {
    let mut taken = std::mem::take(counted);
    let advanced = tokio::task::spawn_blocking(move || {
        let advanced = advance(&mut taken);
        (advanced, taken)
    });
    let (advanced, taken) = advanced.await.context("read the session's files")?;
    *counted = taken;
    advanced
}

/// What each record of a reading of `space` copies in: this machine, the
/// space's mode and its repository's origin.
async fn copied(daemon: &dyn Daemon, space: &Space) -> Result<Copied> {
    let machine = daemon.machines().this_machine().await?;
    let origin = match space.repository_id() {
        Some(id) => Some(daemon.repositories().repository(id).await?.source),
        None => None,
    };
    Ok(Copied {
        machine: machine.map(|machine| machine.id),
        mode: space.agent_mode().to_string(),
        origin,
    })
}

/// `mutex` locked: a reader that panicked left the requests as they were.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests;
