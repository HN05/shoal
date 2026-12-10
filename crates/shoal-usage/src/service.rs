use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Mutex,
};

use anyhow::{Context as _, Result};
use shoal_daemon_base::log;
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::{
    env::Environment,
    model::Space,
    transcripts::{Found, SpaceSessions},
};
use shoal_store::Store;
use shoal_time::UnixTime;
use tokio::sync::Notify;

use crate::{
    daemon::Daemon,
    entries,
    files::{Advanced, SessionFiles},
    history,
    located::{self, Copied, Located},
    plan::{self, Cause, Step},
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
    /// of its agent `execution` runs ended; without one, of its current
    /// agent.
    pub fn turn_ended(&self, space: SpaceId, execution: Option<ExecutionId>) {
        self.ask(space, Cause::TurnEnded { execution });
    }

    /// Record the rest of the usage of the sessions the agent `execution`
    /// ran in the space `space`, once it ended.
    pub fn exited(&self, space: SpaceId, execution: ExecutionId) {
        self.ask(space, Cause::Exited { execution });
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
        let mut sessions = daemon.spaces().space_sessions(&space.id).await?;
        (sessions.sessions).retain(|session| plan::concerns(&asked.cause, session));
        let copied = copied(daemon, &space).await?;
        for located in self.locate(sessions).await? {
            let source = located.source(&copied);
            (self.read_session(readings, &space.id, located, &asked.cause, &source)).await?;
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

    /// The sessions of `sessions` whose files this machine has.
    async fn locate(&self, sessions: SpaceSessions) -> Result<Vec<Located>> {
        let (home, inherited) = (self.home.clone(), self.inherited.clone());
        let located =
            tokio::task::spawn_blocking(move || located::locate((&home, &inherited), &sessions));
        located.await.context("look for the sessions' files")?
    }

    /// Record the responses of `located`, a session of the space `space`,
    /// whose records hold `source`, that a reading `cause` asks for
    /// completes, with where its reading ended.
    async fn read_session(
        &self,
        readings: &mut Readings,
        space: &SpaceId,
        located: Located,
        cause: &Cause,
        source: &Source,
    ) -> Result<()> {
        let key = (space.clone(), located.reported.session.clone());
        let recorded = self.recorded(&key);
        let unread = plan::unread(&located.sizes, &recorded);
        let Some(step) = plan::step(cause, &located.reported, unread) else {
            return Ok(());
        };
        let reading = (readings.sessions.remove(&key)).unwrap_or_else(|| located.reading(recorded));
        let read = async {
            let advanced = advance(reading, located.found, step, &mut readings.counted).await?;
            let position = Position {
                space: key.0.clone(),
                session: key.1.clone(),
                files: advanced.ends,
            };
            self.record(source, advanced.responses, position).await?;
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

    /// Where the last reading of the session `key` names ended.
    fn recorded(&self, (space, session): &(SpaceId, AgentSessionId)) -> BTreeMap<PathBuf, u64> {
        let position = positions::of(&self.store.state(), space, session);
        position.map(|position| position.files).unwrap_or_default()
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

/// `reading` once it read what `found`, its session's files, gained and
/// took `step`, on the blocking pool, counting in `counted`.
async fn advance(
    reading: SessionFiles,
    found: Found,
    step: Step,
    counted: &mut Counted,
) -> Result<Advanced> {
    let mut taken = std::mem::take(counted);
    let advanced = tokio::task::spawn_blocking(move || {
        let advanced = reading.advance(&found, step, &mut taken);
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
