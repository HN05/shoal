//! The service over stand-ins for the rest of the daemon, which the tests
//! of usage build: spaces whose agents keep Claude Code sessions under a
//! temporary home.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, member_ids::MemberId,
    repository_ids::RepositoryId, space_ids::SpaceId,
};
use shoal_protocol::{
    agent::Agent,
    hub::Machine,
    integrations::IntegrationKind,
    model::{Repository, Space},
    paths::Paths,
    transcripts::{ReportedSession, SpaceSessions},
};

use crate::{
    Meter,
    daemon::{Daemon, Machines, Repositories, Settings, Spaces},
};

/// An agent the fixture serves over ACP.
pub(crate) const ACP_AGENT: &str = "claude-acp";

/// The schemas beside core that the stores of the subsystem's tests keep.
const TESTED: shoal_store::Schemas = &[&crate::SCHEMA];

/// The service over a stand-in daemon, with its home.
pub(crate) struct Fixture {
    pub root: tempfile::TempDir,
    pub store: shoal_store::Store,
    pub meter: Meter,
    pub daemon: StandIn,
}

/// The spaces a test records, each with its sessions.
#[derive(Default)]
pub(crate) struct StandIn {
    spaces: Mutex<BTreeMap<SpaceId, (Space, Vec<ReportedSession>)>>,
    repository: Option<Repository>,
}

impl Fixture {
    pub async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let store = Self::store(root.path()).await;
        let meter = Meter::new(
            store.clone(),
            Paths::for_test(root.path()),
            Default::default(),
        );
        let repository = shoal_protocol::test_support::repository("r1", &root.path().join("app"));
        Self {
            root,
            store,
            meter,
            daemon: StandIn {
                repository: Some(repository),
                ..StandIn::default()
            },
        }
    }

    /// The service as a restarted daemon has it: over the same store and
    /// home, with nothing in memory.
    pub fn restarted(&self) -> Meter {
        Meter::new(
            self.store.clone(),
            Paths::for_test(self.root.path()),
            Default::default(),
        )
    }

    async fn store(root: &Path) -> shoal_store::Store {
        let path = root.join("state.db");
        shoal_store::test_support::unsynced_store_with(path, TESTED)
            .await
            .unwrap()
    }

    /// Record the chat `id` of the repository `r1`, in the mode `mode`.
    pub async fn space(&self, id: &str, mode: &str) -> SpaceId {
        let space = shoal_protocol::test_support::chat(id, Some("r1"), mode, self.root.path());
        let recorded = space.id.clone();
        (self.store)
            .write(move |tx| shoal_store::test_support::seeds::bare_space(tx, &recorded))
            .await
            .unwrap();
        let entry = (space.clone(), Vec::new());
        lock(&self.daemon.spaces).insert(space.id.clone(), entry);
        space.id
    }

    /// Record that the agent `execution` of the space `space` runs the
    /// Claude Code session `session`, as the space's current one.
    pub async fn runs(&self, space: &SpaceId, execution: &str, session: &str) {
        let (id, recorded) = (execution.to_owned(), space.clone());
        (self.store)
            .write(move |tx| {
                let state = shoal_protocol::state::ExecutionState::Running;
                shoal_store::test_support::seeds::bare_execution(tx, &id, &recorded, state)
            })
            .await
            .unwrap();
        self.report(space, execution, session, true);
    }

    /// Record that the agent `execution`, which ran the session `session`
    /// of the space `space`, ended, as the agents' end records it: the
    /// space keeps the session as its last, or `forgets` it, as a done
    /// space does.
    pub async fn end(&self, space: &SpaceId, execution: &str, session: &str, forgets: bool) {
        let (id, ended) = (
            ExecutionId::from(execution),
            (space.clone(), session.to_owned()),
        );
        (self.store)
            .write(move |tx| {
                shoal_store::test_support::seeds::ended_execution(tx, &id)?;
                let session = AgentSessionId::from(ended.1.as_str());
                crate::record_end(tx, (&ended.0, &session), (&Agent::from("claude"), &id));
                Ok(())
            })
            .await
            .unwrap();
        self.forget(space, session);
        if !forgets {
            self.report(space, execution, session, false);
        }
    }

    /// Report that the agent `execution` of the space `space` runs the
    /// session `session`, or ran it.
    fn report(&self, space: &SpaceId, execution: &str, session: &str, current: bool) {
        self.report_by(space, ("claude", execution), session, current);
    }

    /// Report that `agent` runs the session `session` of the space `space`
    /// as the execution `execution`, or ran it.
    pub fn report_by(
        &self,
        space: &SpaceId,
        (agent, execution): (&str, &str),
        session: &str,
        current: bool,
    ) {
        let mut spaces = lock(&self.daemon.spaces);
        let (_, sessions) = spaces.get_mut(space).expect("a recorded space");
        sessions.retain(|reported| reported.session.as_str() != session);
        sessions.push(ReportedSession {
            agent: agent.into(),
            session: AgentSessionId::from(session),
            execution: Some(ExecutionId::from(execution)),
            current,
            continued_from: None,
        });
    }

    /// Forget that an agent of the space `space` ran the session `session`.
    fn forget(&self, space: &SpaceId, session: &str) {
        let mut spaces = lock(&self.daemon.spaces);
        let (_, sessions) = spaces.get_mut(space).expect("a recorded space");
        sessions.retain(|reported| reported.session.as_str() != session);
    }

    /// The transcript of the Claude Code session `session`.
    pub fn transcript(&self, session: &str) -> PathBuf {
        let project = self.root.path().join(".claude/projects/-work-app");
        std::fs::create_dir_all(&project).unwrap();
        project.join(format!("{session}.jsonl"))
    }
}

impl Daemon for StandIn {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn repositories(&self) -> &dyn Repositories {
        self
    }

    fn machines(&self) -> &dyn Machines {
        self
    }
}

impl Spaces for StandIn {
    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<SpaceId>>> {
        Box::pin(async { Ok(lock(&self.spaces).keys().cloned().collect()) })
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        Box::pin(async { Ok(lock(&self.spaces).get(id).map(|(space, _)| space.clone())) })
    }

    fn space_sessions<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<SpaceSessions>> {
        Box::pin(async move {
            let spaces = lock(&self.spaces);
            let (_, sessions) = spaces.get(id).with_context(|| format!("no space {id}"))?;
            Ok(SpaceSessions {
                sessions: sessions.clone(),
                integrations: BTreeMap::from([
                    ("claude".into(), IntegrationKind::Claude),
                    (ACP_AGENT.into(), IntegrationKind::Acp),
                ]),
                environments: Vec::new(),
            })
        })
    }
}

impl Settings for StandIn {
    fn integration<'a>(
        &'a self,
        _: &'a Space,
        _: &'a Agent,
    ) -> BoxFuture<'a, Result<IntegrationKind>> {
        Box::pin(async { Ok(IntegrationKind::Claude) })
    }
}

impl Repositories for StandIn {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>> {
        Box::pin(async move {
            (self.repository.clone())
                .filter(|repository| repository.id == *id)
                .with_context(|| format!("no repository {id}"))
        })
    }
}

impl Machines for StandIn {
    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>> {
        Box::pin(async {
            Ok(Some(Machine {
                id: MemberId::from("m-desk"),
                name: "desk".to_owned(),
            }))
        })
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
