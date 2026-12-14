use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context as _, Result};
use shoal_daemon_base::{log, notifications::Notifications};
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
    drift::{self, Drift, Gained},
    entries,
    files::{Advanced, SessionFiles},
    follow_ups::FollowUps,
    history,
    located::{self, Copied, Located},
    plan::{self, Cause, Standing},
    positions::{self, Position, Stage},
    reading::{Counted, Response},
    source::Source,
    summaries::{self, Caught},
};

pub struct Meter {
    store: Store,
    paths: Paths,
    inherited: Environment,
    notifications: Arc<Notifications>,
    asked: Mutex<VecDeque<Asked>>,
    arrived: Notify,
    served: AtomicBool,
}

#[derive(Debug)]
struct Asked {
    space: SpaceId,
    cause: Cause,
    done: Option<oneshot::Sender<()>>,
}

/// What the readings keep in memory between them. Losing it loses no
/// record: a reading without it reads each session from its start, and the
/// responses the store recorded count again.
#[derive(Default)]
struct Readings {
    counted: Counted,
    loaded: HashSet<SpaceId>,
    sessions: HashMap<(SpaceId, AgentSessionId), SessionFiles>,
}

impl Meter {
    pub fn new(
        store: Store,
        paths: Paths,
        inherited: Environment,
        notifications: Arc<Notifications>,
    ) -> Self {
        Self {
            store,
            paths,
            inherited,
            notifications,
            asked: Mutex::new(VecDeque::new()),
            arrived: Notify::new(),
            served: AtomicBool::new(false),
        }
    }

    pub fn turn_ended(&self, space: SpaceId, execution: Option<ExecutionId>, ended: UnixTime) {
        self.ask(space, Cause::TurnEnded { execution, ended });
    }

    pub fn exited(&self, space: SpaceId) {
        self.ask(space, Cause::Exited);
    }

    /// Runs before the space's removal deletes what usage keeps of its
    /// sessions. Unless [`Self::serve`] or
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

    /// The daemon marks it before it can remove a space, so a reading waited
    /// for meanwhile waits for the loop to take it.
    pub fn serve(&self) {
        self.served.store(true, Ordering::Release);
    }

    pub async fn run(&self, daemon: &dyn Daemon) {
        self.serve();
        self.summarize().await;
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

    /// Count the records the summaries do not count yet, a page in each
    /// write, so that a long history holds the store for no long write.
    async fn summarize(&self) {
        loop {
            match self.store.write(summaries::catch_up_page).await {
                Ok(Caught::Up) => return,
                Ok(Caught::Behind) => {}
                Err(error) => {
                    log!("usage: summaries not brought up to date: {error:#}");
                    return;
                }
            }
        }
    }

    /// One at a time, so a reading asked for ahead of the others runs next.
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

    fn next_asked(&self) -> Option<Asked> {
        lock(&self.asked).pop_front()
    }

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

    /// Includes those whose reading did not finish, which the space may have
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

    /// The space no longer reports the integration of an agent it forgot.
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
        let account = crate::accounts::of(&self.store.state(), &located.execution);
        let source = located.source(copied, account);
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
            let read = (advanced.responses, advanced.gained);
            (self.record(&advanced.source, read, position)).await?;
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

    async fn record(
        &self,
        source: &Source,
        (responses, gained): (Vec<Response>, Option<Gained>),
        position: Position,
    ) -> Result<()> {
        let now = UnixTime::now();
        let made: Vec<_> = (responses.into_iter())
            .map(|response| source.record(response, now))
            .collect();
        let found = Drift {
            tool: source.tool.clone(),
            session: source.session.clone(),
            at: now,
        };
        let follow_ups = (self.store)
            .write(move |tx| {
                entries::append(tx, &position.space, &made)?;
                summaries::catch_up(tx)?;
                positions::record(tx, position)?;
                let judged = gained.map(|gained| drift::record(tx, gained, found));
                Ok(judged.transpose()?.unwrap_or_default())
            })
            .await?;
        self.follow_up(follow_ups);
        Ok(())
    }

    /// Runs `follow_ups` after the commit of the reading that returned them.
    fn follow_up(&self, follow_ups: FollowUps) {
        for drift in &follow_ups.unmetered {
            log!(
                "usage: session {} of {} gained assistant messages but no usage",
                drift.session,
                drift::shown(&drift.tool)
            );
        }
        if follow_ups.user_alerted {
            self.notifications.recorded();
        }
    }
}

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
