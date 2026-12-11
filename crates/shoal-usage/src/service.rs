use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context as _, Result};
use shoal_daemon_base::log;
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::{
    agent::Agent,
    env::Environment,
    model::Space,
    paths::Paths,
    transcripts::{Environments, ReportedSession, SpaceSessions},
};
use shoal_store::Store;
use shoal_time::UnixTime;
use tokio::sync::{Notify, oneshot};

use crate::{
    daemon::Daemon,
    entries,
    files::{Advanced, SessionFiles},
    history,
    located::{self, Copied, Located},
    plan::{self, Cause, Standing},
    positions::{self, Position, Stage},
    reading::{Counted, Response},
    source::Source,
};

/// The usage subsystem's service: it reads the sessions of a space's agents when it
/// is asked to, one reading after another, and records their responses.
pub struct Meter {
    store: Store,
    /// Where the tools keep their sessions' files without a configured
    /// place: under Shoal's home, in its state for the sessions it serves
    /// over ACP, or where `inherited`, the daemon's environment, says.
    paths: Paths,
    inherited: Environment,
    asked: Mutex<VecDeque<Asked>>,
    arrived: Notify,
    /// Whether the reading loop runs or is about to, which a reading
    /// waited for needs.
    served: AtomicBool,
}

/// A reading a space's agent asked for.
#[derive(Debug)]
struct Asked {
    space: SpaceId,
    cause: Cause,
    /// Told once the reading ended, for an asker that waits for it.
    done: Option<oneshot::Sender<()>>,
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
    pub fn new(store: Store, paths: Paths, inherited: Environment) -> Self {
        Self {
            store,
            paths,
            inherited,
            asked: Mutex::new(VecDeque::new()),
            arrived: Notify::new(),
            served: AtomicBool::new(false),
        }
    }

    /// Record the usage of the sessions of the space `space` once the turn
    /// of its agent `execution` runs ended at `ended`; without an
    /// execution, of its current agent.
    pub fn turn_ended(&self, space: SpaceId, execution: Option<ExecutionId>, ended: UnixTime) {
        self.ask(space, Cause::TurnEnded { execution, ended });
    }

    /// Record the rest of the usage of the sessions of the space `space`
    /// whose agents ended, as their ends recorded with
    /// [`crate::record_end`].
    pub fn exited(&self, space: SpaceId) {
        self.ask(space, Cause::Exited);
    }

    /// Record the usage of the sessions of the space `space` that its
    /// agents left unread, ahead of the readings asked for before, and
    /// return once it is recorded or failed, as before the space's removal
    /// deletes what usage keeps of them. Unless [`Self::serve`] or
    /// [`Self::run`] says a reading loop runs, it returns at once.
    pub async fn read_now(&self, space: SpaceId) {
        if !self.served.load(Ordering::Acquire) {
            return;
        }
        let (done, read) = oneshot::channel();
        self.ask_first(space, done);
        // The loop drops the sender as it stops.
        let _ = read.await;
    }

    /// Ask for a reading of the space `space` ahead of every other, which
    /// tells `done` once it ended.
    fn ask_first(&self, space: SpaceId, done: oneshot::Sender<()>) {
        let asked = Asked {
            space,
            cause: Cause::Exited,
            done: Some(done),
        };
        lock(&self.asked).push_front(asked);
        self.arrived.notify_one();
    }

    fn ask(&self, space: SpaceId, cause: Cause) {
        let asked = Asked {
            space,
            cause,
            done: None,
        };
        lock(&self.asked).push_back(asked);
        self.arrived.notify_one();
    }

    /// Mark that a reading loop runs, or will before long, as the daemon
    /// does before it can remove a space, so a reading waited for meanwhile
    /// waits for the loop to take it.
    pub fn serve(&self) {
        self.served.store(true, Ordering::Release);
    }

    /// Reads what an earlier daemon left unread of each space's sessions,
    /// then each reading asked for, in turn, until dropped.
    pub async fn run(&self, daemon: &dyn Daemon) {
        self.serve();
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

    /// Take each reading asked for so far, in turn, one at a time, so a
    /// reading asked for ahead of the others runs next.
    async fn read_asked(&self, daemon: &dyn Daemon, readings: &mut Readings) {
        while let Some(asked) = self.next_asked() {
            if let Err(error) = self.read_space(daemon, readings, &asked).await {
                log!("usage of space {} not recorded: {error:#}", asked.space);
            }
            if let Some(done) = asked.done {
                let _ = done.send(());
            }
        }
    }

    /// The reading asked for that comes next.
    fn next_asked(&self) -> Option<Asked> {
        lock(&self.asked).pop_front()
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
        let (sessions, standings) = self.sessions(daemon, &space, &asked.cause).await?;
        let copied = copied(daemon, &space).await?;
        for located in self.locate(&space.id, sessions).await? {
            let standing =
                (standings.get(&located.reported.session).copied()).unwrap_or(Standing::Running);
            let read = (located, standing);
            (self.read_session(readings, &space.id, read, &asked.cause, &copied)).await?;
        }
        Ok(())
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

    /// The sessions of `space` that a reading `cause` asks for may take,
    /// with where each one's agent stands: those the space reports, and
    /// those whose reading did not finish, which the space may have
    /// forgotten.
    async fn sessions(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        cause: &Cause,
    ) -> Result<(SpaceSessions, HashMap<AgentSessionId, Standing>)> {
        let mut sessions = daemon.spaces().space_sessions(&space.id).await?;
        let unfinished = positions::unfinished(&self.store.state(), &space.id);
        sessions.sessions = plan::sessions(sessions.sessions, &unfinished);
        self.resolve_integrations(daemon, space, &mut sessions)
            .await?;
        let standings = self.standings(&space.id, &sessions.sessions).await?;
        (sessions.sessions).retain(|session| {
            let standing = (standings.get(&session.session).copied()).unwrap_or(Standing::Running);
            plan::step(cause, session, standing, true).is_some()
        });
        Ok((sessions, standings))
    }

    /// Give `sessions` the integration of each agent that ran one, which
    /// the space no longer reports for an agent it forgot.
    async fn resolve_integrations(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        sessions: &mut SpaceSessions,
    ) -> Result<()> {
        for reported in &sessions.sessions {
            if !sessions.integrations.contains_key(&reported.agent) {
                let integration = daemon
                    .settings()
                    .integration(space, &reported.agent)
                    .await?;
                (sessions.integrations).insert(reported.agent.clone(), integration);
            }
        }
        Ok(())
    }

    /// Where the agent of each of `sessions`, of the space `space`, stands.
    async fn standings(
        &self,
        space: &SpaceId,
        sessions: &[ReportedSession],
    ) -> Result<HashMap<AgentSessionId, Standing>> {
        let executions: Vec<ExecutionId> = (sessions.iter())
            .filter_map(|session| session.execution.clone())
            .collect();
        let recorded: HashSet<ExecutionId> = (self.store)
            .read(move |db| {
                let mut recorded = HashSet::new();
                for execution in executions {
                    if shoal_store::find_execution(db.state(), &execution)?.is_some() {
                        recorded.insert(execution);
                    }
                }
                Ok(recorded)
            })
            .await?;
        let state = self.store.state();
        let standing = |session: &ReportedSession| {
            let position = positions::of(&state, space, &session.session);
            let execution = session.execution.as_ref();
            let runs = execution.is_some_and(|execution| recorded.contains(execution));
            plan::standing(session, position.as_ref(), runs)
        };
        Ok((sessions.iter())
            .map(|session| (session.session.clone(), standing(session)))
            .collect())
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
        let environments = Environments::of_space(
            (&self.paths, space),
            &sessions.environments,
            &self.inherited,
        );
        let located = tokio::task::spawn_blocking(move || {
            located::locate(&environments, &sessions, recorded)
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
        (located, standing): (Located, Standing),
        cause: &Cause,
        copied: &Copied,
    ) -> Result<()> {
        let key = (space.clone(), located.reported.session.clone());
        let unread = plan::unread(&located.sizes, &located.recorded);
        let Some(step) = plan::step(cause, &located.reported, standing, unread) else {
            return Ok(());
        };
        let agent = located.reported.agent.clone();
        let source = located.source(copied);
        let reading = match readings.sessions.remove(&key) {
            Some(mut reading) => {
                reading.renew(located.found, source);
                reading
            }
            None => located.into_reading(source),
        };
        let advance = move |counted: &mut Counted| reading.advance(step, counted);
        self.take_step(readings, (key, agent), advance).await
    }

    /// Record the responses that `advance`, a step of the reading of the
    /// session `key` names, which `agent` runs, completes, with where it
    /// ended, and keep the reading unless it finished.
    async fn take_step(
        &self,
        readings: &mut Readings,
        (key, agent): ((SpaceId, AgentSessionId), Agent),
        advance: impl FnOnce(&mut Counted) -> Result<Advanced> + Send + 'static,
    ) -> Result<()> {
        let read = async {
            let advanced = on_pool(&mut readings.counted, advance).await?;
            let stage = match advanced.reading {
                Some(_) => Stage::Reading,
                None => Stage::Finished,
            };
            let position = Position {
                space: key.0.clone(),
                session: key.1.clone(),
                agent,
                execution: advanced.source.execution.clone(),
                stage,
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
                positions::record(tx, position)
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

mod turns;

#[cfg(test)]
mod tests;
