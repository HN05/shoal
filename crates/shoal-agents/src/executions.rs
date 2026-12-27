//! Registering and tracking executions. Terminal I/O stays in the execution
//! wrapper.
pub mod completion;
pub mod decide;
pub mod homes;
pub mod lifecycle;
mod python;
pub mod records;
pub mod reregistration;
mod setup;
mod skills;
pub mod stopping;
pub(crate) mod tier;

use crate::Agents;
use crate::caches::CacheDirectories;
use crate::config::repo::Cache;
use crate::daemon::Daemon;
use crate::follow_ups::{Call, FollowUps};
use crate::log;
use crate::model::CopyIgnored;
use crate::model::Execution;
use crate::model::ExecutionPlan;
use crate::model::MergePlan;
use crate::model::PortReservation;
use crate::model::Repository;
use crate::model::Space;
use crate::model::Workspace;
use crate::places::ExecutionPlace;
use crate::process::execution::Processes;
use crate::process::identity as process;
use crate::process::identity::Identity;
use crate::protocol::Reattach;
use crate::protocol::timing;
use crate::refusal::{Reason, Refusal};
use crate::state::ExecutionState;
use anyhow::{Context, Result, bail, ensure};
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::claims::Claim as ResourceClaim;
use shoal_daemon_base::gates::Gate;
use shoal_daemon_base::signals::Wake;
use shoal_ids::cache_claim_ids::CacheClaimId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::cache_claims::Claim;
use shoal_protocol::demos::Launch;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store;
use shoal_store::StoredExecution;
use shoal_store::among::Among;
use shoal_store::lifecycle::Generation;
use shoal_store::{State, Write};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::watch;

pub mod registrations;
pub mod reservation;
pub mod state;
pub mod stop_requests;

pub use completion::agent_execution_space;
pub use reservation::Reserved;

/// The worktree an execution runs in, with its lifecycle generation when the
/// start first looked at it.
#[derive(Clone, Debug)]
pub struct FirstLook {
    pub worktree: WorktreeId,
    pub generation: Generation,
}
pub use shoal_protocol::executions::ExecutionKind;
pub use state::{Connections, Executions};
pub use stopping::StopPolicy;
pub use stopping::{Save, SpaceStop, StopRequest, UnprovenStop};

/// A restored connection for a wrapper whose command kept running.
#[derive(Debug)]
pub struct ReattachedExecution {
    pub space: Space,
    pub stop: watch::Receiver<bool>,
    /// The stop the previous daemon asked of it, which its connection
    /// resumes.
    pub stopping: Option<StopRequest>,
    /// What the previous daemon kept of the pause of a wrapper that waits
    /// to restore its agent.
    pub waiting: Option<decide::EarlierPause>,
}

/// Why a reattaching wrapper gets no connection. A refusal is made
/// explicitly; an error that `?` converts leaves the reattachment
/// undecided.
#[derive(Debug)]
pub enum ReattachFailure {
    /// The request names no execution of that wrapper: its record, scope
    /// token or identities do not match. The wrapper stops its command.
    Refused(anyhow::Error),
    /// The daemon could not decide, as when its store refuses a write. The
    /// wrapper keeps its command and tries again.
    Undecided(anyhow::Error),
}

impl From<anyhow::Error> for ReattachFailure {
    fn from(error: anyhow::Error) -> Self {
        Self::Undecided(error)
    }
}

impl ReattachFailure {
    pub fn refused(reason: &'static str) -> Self {
        Self::Refused(anyhow::anyhow!(reason))
    }
}

/// Refuse the reattachment for `reason` unless `check` holds.
pub fn refuse_unless(check: bool, reason: &'static str) -> Result<(), ReattachFailure> {
    match check {
        true => Ok(()),
        false => Err(ReattachFailure::refused(reason)),
    }
}

/// What a reattaching wrapper's execution record gives its connection.
struct Reattachment {
    space: SpaceId,
    /// The agent execution whose process tree registered it.
    agent_execution: Option<ExecutionId>,
    narrowing: crate::config::permissions::PermissionsConfig,
    /// The phase it is in again: stopping when the previous daemon asked it
    /// to stop.
    phase: ExecutionState,
}

/// The connection must retain the Git guard through execution completion.
#[derive(Debug)]
pub struct StartedExecution {
    pub plan: ExecutionPlan,
    /// The space it runs in, as the registration read it.
    pub space: Space,
    pub stop: watch::Receiver<bool>,
    pub _git_guard: Option<Gate>,
}

/// What a wrapper asks of its execution besides its kind.
#[derive(Default)]
pub struct ExecutionRequest {
    /// The demo the command runs.
    pub demo: Option<Launch>,
    /// Where it runs in a terminal host.
    pub place: Option<ExecutionPlace>,
    /// How a merge runs.
    pub merge: Option<crate::model::MergeOptions>,
    /// Whether it runs a tracked agent, as a chat's one execution does.
    pub agent: bool,
    /// Whether it runs a CI job the daemon's runner claimed, as the
    /// runner's wrapper says.
    pub job: bool,
    /// Whether it pushes for the workspace, as Shoal's own Git operation.
    pub publish: bool,
    /// Whether its wrapper stops instead of reattaching when the daemon
    /// exits.
    pub stops_with_daemon: bool,
    pub shoal_run: bool,
    /// What holds the exclusive caches its command named.
    pub cache_claim: Option<CacheClaimId>,
    pub worktree: Option<WorktreeId>,
}

#[derive(Default)]
struct PreparedExecution {
    setup_cmd: Option<PathBuf>,
    copy_ignored: Option<CopyIgnored>,
    pre_setup: Option<PathBuf>,
    registration_guard: Option<Gate>,
    lifetime_guard: Option<Gate>,
    merge: Option<Box<MergePlan>>,
    resources: Option<ResourceClaim>,
}

/// The record a new execution persists at registration.
#[derive(Clone)]
struct ExecutionRecord {
    id: ExecutionId,
    kind: ExecutionKind,
    /// Whether it runs a tracked agent.
    agent: bool,
    parent_execution: Option<ExecutionId>,
    /// The agent execution whose process tree registers it.
    agent_execution: Option<ExecutionId>,
    wrapper: Option<Identity>,
    demo: Option<Launch>,
    place: Option<ExecutionPlace>,
    /// Its wrapper stops instead of reattaching when the daemon exits.
    stops_with_daemon: bool,
    shoal_run: bool,
    cache_claim: Option<CacheClaimId>,
    worktree: Option<WorktreeId>,
}

impl ExecutionRecord {
    /// Whether its start waits out a lifecycle operation that passes. A
    /// tracked agent's does not: its registration holds the agent queue's
    /// admission, which a stop of its workspace needs.
    fn waits_out_reservations(&self) -> bool {
        self.kind != ExecutionKind::Setup && !self.agent
    }
}

/// The directories a space's processes use: a workspace's repository's
/// caches and the space's temporary directory.
pub struct ProcessDirectories {
    caches: CacheDirectories,
    tmp_dir: Option<PathBuf>,
}

impl ProcessDirectories {
    /// The directories of `workspace`'s processes, its private copies of
    /// the copy caches and those of `claim` among them, created when missing.
    fn prepare(
        repository: &Repository,
        (caches, claim): (&BTreeMap<String, Cache>, Option<&Claim>),
        workspace: &Workspace,
    ) -> Result<Self> {
        let worktree = &workspace.repository.worktree.id;
        Ok(Self {
            caches: cache_directories(repository, (caches, claim), Some(worktree))?,
            tmp_dir: Some(crate::tmp_dirs::directory(repository, &workspace.id)?),
        })
    }

    /// The directories of a chat's processes: its repository's shared
    /// caches, created when missing, none without one, and `tmp_dir`. A
    /// chat has no worktree to keep private copies for.
    fn of_chat(
        repository: Option<&Repository>,
        caches: (&BTreeMap<String, Cache>, Option<&Claim>),
        tmp_dir: Option<PathBuf>,
    ) -> Result<Self> {
        let caches = match repository {
            Some(repository) => cache_directories(repository, caches, None)?,
            None => CacheDirectories::default(),
        };
        Ok(Self { caches, tmp_dir })
    }
}

fn cache_directories(
    repository: &Repository,
    (caches, claim): (&BTreeMap<String, Cache>, Option<&Claim>),
    worktree: Option<&WorktreeId>,
) -> Result<CacheDirectories> {
    match claim {
        Some(claim) => crate::caches::claimed_directories(repository, caches, worktree, claim),
        None => crate::caches::directories(repository, caches, worktree),
    }
}

struct RegisteredExecution {
    id: ExecutionId,
    space: Space,
    plan_space: crate::model::ExecutionSpace,
    scope_token: ScopeToken,
    ports: Vec<PortReservation>,
    environment: std::collections::BTreeMap<String, std::ffi::OsString>,
    stop: watch::Receiver<bool>,
}

/// Operations on the client type [`ExecutionKind`] that only the daemon uses.
pub trait ExecutionKindExt {
    /// Apply the kind's lifecycle checks in the registration transaction.
    fn reserve(
        self,
        tx: &Write<'_>,
        records: &dyn crate::daemon::Records,
        workspace: &Workspace,
        parent_execution: Option<&ExecutionId>,
    ) -> Result<()>;
}

impl ExecutionKindExt for ExecutionKind {
    fn reserve(
        self,
        tx: &Write<'_>,
        records: &dyn crate::daemon::Records,
        workspace: &Workspace,
        parent_execution: Option<&ExecutionId>,
    ) -> Result<()> {
        let workspace_id = &workspace.id;
        // Quarantine may have left a moving workspace failed, which setup
        // would otherwise accept.
        let worktree = &workspace.repository.worktree.id;
        shoal_store::ensure_no_pending_move(&tx.state(), worktree)?;
        match self {
            Self::Command | Self::Merge => {
                reservation::ensure_unreserved(&tx.state(), workspace_id)?;
                shoal_store::require_ready(&tx.state(), workspace_id)?
            }
            Self::Setup => {
                let blocking = executions_in(&tx.state(), worktree, parent_execution);
                if let Some(blocking) = blocking.into_iter().next() {
                    bail!(
                        "workspace has active or unknown execution {blocking}; setup is unavailable until it finishes or is cleared"
                    );
                }
                ensure!(
                    records.setups().reserve_setup(tx, worktree)?,
                    "workspace is busy"
                );
            }
        }
        Ok(())
    }
}

impl Agents {
    /// Register an execution and issue its scope token. The returned receiver
    /// fires when the workspace asks its commands to stop.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn begin_execution(
        &self,
        daemon: &dyn Daemon,
        selector: &str,
        wrapper: Option<Identity>,
        kind: ExecutionKind,
        caller: &Caller,
    ) -> Result<StartedExecution> {
        self.begin_execution_running(daemon, selector, wrapper, kind, caller, None)
            .await
    }

    /// Register an execution and issue its scope token, recording the demo it
    /// runs with it. The returned receiver fires when the workspace asks its
    /// commands to stop.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn begin_execution_running(
        &self,
        daemon: &dyn Daemon,
        selector: &str,
        wrapper: Option<Identity>,
        kind: ExecutionKind,
        caller: &Caller,
        demo: Option<Launch>,
    ) -> Result<StartedExecution> {
        let request = ExecutionRequest {
            demo,
            ..Default::default()
        };
        self.begin_execution_placed(
            daemon,
            &SpaceSelector::from(selector),
            wrapper,
            kind,
            caller,
            request,
        )
        .await
    }

    /// Register the execution of an agent in the space `selector` names, a
    /// workspace's or a chat's, with its scope token, as its wrapper does
    /// before it tracks the agent.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn begin_agent_execution(
        &self,
        daemon: &dyn Daemon,
        selector: &str,
    ) -> Result<StartedExecution> {
        let request = ExecutionRequest {
            agent: true,
            ..Default::default()
        };
        let selector = SpaceSelector::from(selector);
        self.begin_execution_placed(
            daemon,
            &selector,
            None,
            ExecutionKind::Command,
            Caller::root(),
            request,
        )
        .await
    }

    /// End every execution of the space `id` as exited, as their wrappers
    /// report when they exit.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn end_executions(&self, daemon: &dyn Daemon, id: &SpaceId) {
        let executions: Vec<_> = (shoal_store::executions::of_space(&self.store.state(), id)
            .into_iter())
        .map(|execution| execution.id.clone())
        .collect();
        for execution in executions {
            self.end_test_execution(daemon, execution).await;
        }
    }

    /// End execution `id` as its wrapper does once its command exits: the
    /// process group it recorded ends, then it reports the exit, which the
    /// space's log records for an agent.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn end_test_execution(&self, daemon: &dyn Daemon, id: ExecutionId) {
        use rustix::process::{Pid, Signal, kill_process_group};

        let recorded = shoal_store::find_execution(&self.store.state(), &id).unwrap();
        if let Some(execution) = &recorded
            && let Some(name) = execution.agent.clone()
        {
            let ended = shoal_daemon_base::events::AgentEvent {
                source: None,
                name,
                execution_id: Some(id.clone()),
                mode: execution.mode.clone(),
                exit_code: Some(0),
                oom_kills: 0,
                cause: None,
            };
            let kind = shoal_daemon_base::events::EventKind::AgentExited;
            shoal_daemon_base::events::record_agent(&self.store, &execution.space_id, kind, ended)
                .await;
        }
        if let Some(group) = recorded.and_then(|execution| execution.group_id) {
            let leader = Pid::from_raw(group as i32).expect("a recorded group is a process ID");
            let _ = kill_process_group(leader, Signal::KILL);
            while process::group_alive(group).await.unwrap() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        self.finish_execution(daemon, id, ExecutionKind::Command, Some(0))
            .await
            .unwrap();
    }

    /// Register an execution and issue its scope token, recording the demo it
    /// runs, which takes over the lease its preset acquired, and the place it
    /// runs at with it; a demo whose lease ended meanwhile is refused. The
    /// returned receiver fires when the workspace asks its commands to stop.
    pub async fn begin_execution_placed(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        wrapper: Option<Identity>,
        kind: ExecutionKind,
        caller: &Caller,
        request: ExecutionRequest,
    ) -> Result<StartedExecution> {
        let ExecutionRequest {
            demo,
            place,
            merge,
            agent,
            job,
            publish,
            shoal_run,
            cache_claim,
            stops_with_daemon,
            worktree,
        } = request;
        let tier = tier::Runs {
            kind,
            agent,
            publish,
        }
        .tier();
        // An agent's execution is its own, wherever the process that started
        // it runs.
        let agent_execution = match agent {
            false => self.caller_agent(caller).await.map(|agent| agent.execution),
            true => None,
        };
        let launch = demo.clone();
        let record = ExecutionRecord {
            id: ExecutionId::generate(),
            kind,
            agent,
            parent_execution: caller.execution_id().cloned(),
            agent_execution,
            wrapper,
            demo,
            place,
            shoal_run,
            cache_claim,
            stops_with_daemon,
            worktree,
        };
        let (space_id, preparation, registered) = self
            .register_unreserved(daemon, selector, record, caller, merge)
            .await?;
        let PreparedExecution {
            setup_cmd,
            copy_ignored,
            pre_setup,
            registration_guard,
            lifetime_guard,
            merge,
            resources,
        } = preparation;
        // Setup releases its Git gate before the hook; resources remain guarded
        // until pre-setup completes, while merge's gate travels with the plan.
        drop(registration_guard);
        let pre_setup = (self.run_pre_setup(daemon, &registered, kind, pre_setup.as_deref())).await;
        if let Some(resources) = resources {
            resources.release().await?;
        }
        pre_setup?;
        if let Some(launch) = &launch {
            (self.give_demo_its_leases(daemon, &registered.id, &space_id, launch)).await?;
        }
        Ok(StartedExecution {
            plan: ExecutionPlan {
                id: registered.id,
                space: registered.plan_space,
                scope_token: registered.scope_token,
                setup_cmd,
                copy_ignored,
                ports: registered.ports,
                environment: registered.environment,
                merge,
                // Only the runner the daemon launched, not a step's command.
                reports_signals: job && daemon.jobs().runs_job(&space_id).await,
                tier,
            },
            space: registered.space,
            stop: registered.stop,
            _git_guard: lifetime_guard,
        })
    }

    /// Give the demo `launch` of the execution `id` in the space `space` the
    /// leases its preset took. When they ended since, as with the agent that
    /// took them, its start fails with why, and the execution is forgotten:
    /// its wrapper runs nothing before its registration answers.
    async fn give_demo_its_leases(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        space: &SpaceId,
        launch: &shoal_protocol::demos::Launch,
    ) -> Result<()> {
        let Err(error) = daemon
            .leases()
            .give_demo_its_leases(id, space, launch)
            .await
        else {
            return Ok(());
        };
        daemon
            .demos()
            .fail_demo_start(id, format!("{error:#}"))
            .await?;
        self.forget_execution(daemon, id).await?;
        Err(error)
    }

    /// Prepare `record` in the space `selector` names and record it there,
    /// waiting out a lifecycle operation that holds the workspace for a
    /// while, such as an update an agent's start makes, and preparing it
    /// again for the workspace that operation leaves, also when one came and
    /// went while it registered.
    async fn register_unreserved(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        record: ExecutionRecord,
        caller: &Caller,
        merge: Option<crate::model::MergeOptions>,
    ) -> Result<(SpaceId, PreparedExecution, RegisteredExecution)> {
        loop {
            let (space_id, looked, preparation) = self
                .prepare_execution(daemon, selector, &record, caller, merge.clone())
                .await?;
            let error = match self
                .register_execution(daemon, &space_id, record.clone())
                .await
            {
                Ok(registered) => return Ok((space_id, preparation, registered)),
                Err(error) => error,
            };
            let looked = looked.as_ref();
            if !self.reservation_refused(daemon, &error, looked).await? {
                return Err(error);
            }
            if !record.waits_out_reservations() {
                return Err(Refusal::wrap(Reason::NotReady, error));
            }
            // The operation may need the gates the preparation holds.
            drop(preparation);
            if let Some(FirstLook { worktree, .. }) = looked {
                self.await_unreserved(daemon, worktree).await?;
            }
        }
    }

    /// The worktree `record` runs in, with its lifecycle generation at the
    /// start's first look, once no lifecycle operation that passes holds it
    /// where `record` waits those out.
    async fn first_look(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
        record: &ExecutionRecord,
    ) -> Result<FirstLook> {
        let generation = if record.waits_out_reservations() {
            self.await_unreserved(daemon, worktree).await?
        } else {
            daemon.lifecycles().lifecycle_generation(worktree).await?
        };
        Ok(FirstLook {
            worktree: worktree.clone(),
            generation,
        })
    }

    /// Wait until no lifecycle operation that passes holds the worktree,
    /// while the daemon accepts registrations: its own stop holds
    /// workspaces until the work it stops ends.
    pub(crate) async fn await_unreserved(
        &self,
        daemon: &dyn Daemon,
        worktree: &WorktreeId,
    ) -> Result<Generation> {
        let mut closed = self.executions.watch_closure();
        let wanted = || self.executions.ensure_accepting();
        tokio::select! {
            result = daemon.lifecycles().await_reservation_end(worktree, &wanted) => result,
            _ = closed.changed() => Err(state::registrations_closed()),
        }
    }

    /// Whether a lifecycle operation that passes refused the registration
    /// that failed with `error`: one its transaction found, one that holds
    /// the worktree the start `looked` at now, or one that began and ended
    /// after that look, any of which may have left the worktree unverifiable
    /// meanwhile.
    pub async fn reservation_refused(
        &self,
        daemon: &dyn Daemon,
        error: &anyhow::Error,
        looked: Option<&FirstLook>,
    ) -> Result<bool> {
        if error.is::<Reserved>() {
            return Ok(true);
        }
        let Some(FirstLook {
            worktree,
            generation,
        }) = looked
        else {
            return Ok(false);
        };
        let lifecycles = daemon.lifecycles();
        lifecycles.reserved_since(worktree, Some(*generation)).await
    }

    /// Record `record` as an execution of the space `space_id`, with what
    /// its plan reads from the space.
    async fn register_execution(
        &self,
        daemon: &dyn Daemon,
        space_id: &SpaceId,
        record: ExecutionRecord,
    ) -> Result<RegisteredExecution> {
        let mut connections = self.executions.connections().await;
        connections.ensure_accepting()?;
        let home = (self.execution_home_in(daemon, space_id, record.worktree.as_ref())).await?;
        let (id, kind, agent_execution) = (
            record.id.clone(),
            record.kind,
            record.agent_execution.clone(),
        );
        let (home, scope_token, provisions) = self.persist_execution(record, home).await?;
        let homes::Provisions { ports, directories } = provisions;
        let environment = home.environment(&ports, &directories);
        let receiver = connections
            .connect(
                &id,
                kind,
                home.id(),
                scope_token.clone(),
                agent_execution,
                false,
            )
            .await;
        Ok(RegisteredExecution {
            id,
            plan_space: home.plan_space(),
            space: home.into_space(),
            scope_token,
            ports,
            environment,
            stop: receiver,
        })
    }

    /// Reserve the execution's lifecycle, insert its running record and read
    /// its scope token and what its plan takes from `home` in one
    /// transaction, returning the space with that.
    async fn persist_execution(
        &self,
        record: ExecutionRecord,
        home: homes::Home,
    ) -> Result<(homes::Home, ScopeToken, homes::Provisions)> {
        let ExecutionRecord {
            id,
            kind,
            agent,
            parent_execution,
            agent_execution,
            wrapper,
            demo,
            place,
            shoal_run,
            cache_claim,
            stops_with_daemon,
            worktree: _,
        } = record;
        // A place's ownership moves only once no close claims it.
        let unclosed = crate::places::place_claim(place.iter().map(|place| &place.origin));
        let (caches, records) = (home.caches(), self.records.clone());
        self.claims
            .write_unclaimed(unclosed, move |tx| {
                let space_id = home.id();
                home.reserve(tx, &*records, kind, agent, parent_execution.as_ref())?;
                let scope_token = home.scope_token(&tx.state())?;
                // Only commands may reattach: setup and merge hold daemon
                // gates that a restart releases.
                let reattach_token = (kind == ExecutionKind::Command).then_some(&scope_token);
                let record = StoredExecution {
                    worktree_id: home.worktree_id().cloned(),
                    shoal_run,
                    wrapper: wrapper.clone(),
                    ..StoredExecution::default()
                };
                records::insert(tx, (&id, space_id), record);
                let claim = (cache_claim.as_ref())
                    .map(|claim| crate::cache_claims::give_to_execution(tx, claim, &id))
                    .transpose()?;
                // Under the write lock emptying caches takes, and undone with the
                // execution's record when the directories cannot be prepared.
                let provisions = home.provide(&tx.state(), &*records, (&caches, claim.as_ref()))?;
                let registration = registrations::Registration {
                    scope_token: reattach_token.cloned(),
                    agent_execution: agent_execution.clone(),
                    stops_with_daemon,
                    restarted_from: Vec::new(),
                };
                registrations::record(tx, &id, registration);
                if let Some(demo) = &demo {
                    records.demos().record_demo(tx, &id, space_id, demo)?;
                }
                if let Some(place) = &place {
                    crate::places::record_execution_place(tx, &id, space_id, place)?;
                }
                Ok((home, scope_token, provisions))
            })
            .await
    }

    async fn run_pre_setup(
        &self,
        daemon: &dyn Daemon,
        registered: &RegisteredExecution,
        kind: ExecutionKind,
        pre_setup: Option<&Path>,
    ) -> Result<()> {
        // Only a workspace's setup has a pre-setup hook.
        let (Some(command), Some(workspace)) = (pre_setup, registered.space.to_workspace()) else {
            return Ok(());
        };
        let workspace = &workspace;
        if let Err(error) = async {
            crate::hooks::run_detached(
                crate::hooks::Hook::PreSetup,
                workspace,
                command,
                (&self.paths, self.config.inherited()),
                &registered.environment,
            )
            .await?;
            daemon.lifecycles().verify_worktree(workspace).await
        }
        .await
        {
            self.finish_execution(daemon, registered.id.clone(), kind, Some(1))
                .await?;
            let failed = daemon
                .lifecycles()
                .fail_preparation(&workspace.repository.worktree.id, format!("{error:#}"));
            failed.await?;
            return Err(error);
        }
        Ok(())
    }

    /// Prepare `record` in the space `selector` names, returning that space
    /// with the start's first look at the worktree it runs in.
    async fn prepare_execution(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        record: &ExecutionRecord,
        caller: &Caller,
        merge: Option<crate::model::MergeOptions>,
    ) -> Result<(SpaceId, Option<FirstLook>, PreparedExecution)> {
        if let Some(wrapper) = &record.wrapper {
            ensure!(
                process::alive(wrapper)?,
                "execution wrapper is no longer alive"
            );
        }
        let preparation = match self.execution_workspace(daemon, selector, record).await? {
            Ok(workspace) => {
                // An operation that passes, such as a reclamation, may leave
                // the worktree unverifiable until it ends; registration
                // checks again in its transaction, and a failed one compares
                // the generation with this.
                let worktree = &workspace.repository.worktree.id;
                let seen = self.first_look(daemon, worktree, record).await?;
                let preparation = self
                    .prepare_execution_kind(daemon, &workspace, record.kind, caller, merge)
                    .await?;
                (workspace.id, Some(seen), preparation)
            }
            // A chat runs only its agent, which its registration checks, with
            // nothing to prepare.
            Err(chat) => (chat.id, None, PreparedExecution::default()),
        };
        Ok(preparation)
    }

    /// The workspace `record` runs in: the worktree it names as the space
    /// `selector` reaches it, else the space's own, or the space itself
    /// when it is no workspace.
    async fn execution_workspace(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        record: &ExecutionRecord,
    ) -> Result<Result<Workspace, Space>> {
        let Some(worktree) = &record.worktree else {
            return Ok(daemon.spaces().space(selector).await?.into_workspace());
        };
        // Its guards check only a setup's worktree, which need not be the
        // one the space works in.
        ensure!(
            record.kind == ExecutionKind::Setup,
            "a {} runs in the worktree its space works in; only setup names another",
            record.kind
        );
        let space = self.space_running(daemon, selector, Some(worktree)).await?;
        let spaces = daemon.spaces();
        spaces.prepared_workspace(&space, worktree).await.map(Ok)
    }

    /// The space `selector` names. The user, whom no selector names as a
    /// space, runs an execution only in a `worktree` they have access to.
    pub(crate) async fn space_running(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        worktree: Option<&WorktreeId>,
    ) -> Result<SpaceId> {
        match worktree.is_some() && selector.selects_root() {
            true => Ok(SpaceId::root()),
            false => daemon.spaces().select_space_id(selector).await,
        }
    }

    /// `merge` says how a merge runs, which its review gate may refuse
    /// `caller` first; a scoped `caller`'s merge needs its permission.
    async fn prepare_execution_kind(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        kind: ExecutionKind,
        caller: &Caller,
        merge: Option<crate::model::MergeOptions>,
    ) -> Result<PreparedExecution> {
        match kind {
            ExecutionKind::Command => Ok(PreparedExecution::default()),
            ExecutionKind::Merge => {
                let guard = self.gates.lock_git(workspace.repository_id()).await;
                let options = merge.unwrap_or_default();
                let merge = daemon
                    .merges()
                    .prepare_merge(&SpaceSelector::id(&workspace.id), &options, caller)
                    .await?;
                daemon.merges().authorize_merge(&merge, caller).await?;
                if let Some(worker) = &options.worker {
                    daemon.merges().record_merge_plan(worker, &merge).await?;
                }
                Ok(PreparedExecution {
                    merge: Some(Box::new(merge)),
                    lifetime_guard: Some(guard),
                    ..Default::default()
                })
            }
            ExecutionKind::Setup => self.prepare_setup(daemon, workspace).await,
        }
    }

    pub async fn record_execution_child(
        &self,
        id: ExecutionId,
        child: Option<Identity>,
        group_id: u32,
    ) -> Result<()> {
        let records = self.records.clone();
        (self.store)
            .write(move |tx| record_child(tx, &*records, &id, child, group_id))
            .await
    }

    /// Forget the exited child of an execution whose wrapper starts another,
    /// once what it left running is proven stopped, as a paused agent's is,
    /// and the space the next run starts in is still where it was recorded.
    /// Unproven survivors keep the child's identity, so the next run cannot
    /// register over the evidence.
    pub async fn release_exited_child(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        space: &SpaceId,
    ) -> Result<()> {
        match self
            .pause_agent_execution(daemon, id, space, timing::PROCESS_PROOF_TIMEOUT)
            .await?
        {
            crate::control::Pause::Paused => {}
            crate::control::Pause::Unproven(issue) => {
                bail!("the previous run left processes Shoal cannot prove stopped: {issue}")
            }
        }
        self.execution_home(daemon, space).await.map(drop)
    }

    /// Close an execution. `exit_code` is `None` when the wrapper disconnected
    /// without reporting; such executions stay recorded as unknown. Returns
    /// whether the command's processes are verifiably gone. The reporting
    /// wrapper remains alive until its completion acknowledgement.
    pub async fn finish_execution(
        &self,
        daemon: &dyn Daemon,
        id: ExecutionId,
        kind: ExecutionKind,
        exit_code: Option<i32>,
    ) -> Result<bool> {
        let issue = self
            .verify_execution_end(daemon, &id, exit_code, None)
            .await?;
        self.complete_execution(daemon, &id, kind, exit_code, issue)
            .await
    }

    /// What keeps the processes of execution `id`, which reported
    /// `exit_code`, from being proven stopped, if anything does, decided
    /// from `cleared`, where given: a scan taken since the command reported
    /// its exit that found nothing of it left, and stopped nothing.
    pub async fn verify_execution_end(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        exit_code: Option<i32>,
        cleared: Option<process::Scan>,
    ) -> Result<Option<String>> {
        self.forget_proxy_reports(daemon, id, exit_code.is_some())
            .await;
        let scan = match (exit_code, cleared) {
            (None, _) => None,
            (Some(_), Some(cleared)) => Some(Ok(cleared)),
            (Some(_), None) => Some(self.completion_scan(id).await?),
        };
        self.execution_completion_issue(daemon, id, scan).await
    }

    /// Scan for the processes of the execution `id`, which reported its exit.
    async fn completion_scan(&self, id: &ExecutionId) -> Result<Result<process::Scan>> {
        // Daemon-side reservations can be registered without a wrapper while
        // a command is prepared. There is no process ownership to reconcile
        // in that state, and a whole-process scan on macOS can observe an
        // unrelated process whose environment is disappearing. Skip that
        // inventory until a wrapper, child, or process group has been
        // recorded.
        let needs_scan =
            shoal_store::find_execution(&self.store.state(), id)?.is_none_or(|execution| {
                execution.wrapper.is_some()
                    || execution.child.is_some()
                    || execution.group_id.is_some()
            });
        Ok(if needs_scan {
            self.inventories.scan(HashSet::from([id.clone()])).await
        } else {
            Ok(process::Scan::default())
        })
    }

    pub async fn finish_execution_after_scan(
        &self,
        daemon: &dyn Daemon,
        id: ExecutionId,
        kind: ExecutionKind,
        exit_code: Option<i32>,
        scan: Option<Result<process::Scan>>,
    ) -> Result<bool> {
        let issue = self.execution_completion_issue(daemon, &id, scan).await?;
        self.complete_execution(daemon, &id, kind, exit_code, issue)
            .await
    }

    /// Record the end of execution `id`, verified unless `issue` names what
    /// keeps its processes from being proven stopped, and follow it up.
    /// Returns whether it was verified.
    async fn complete_execution(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        kind: ExecutionKind,
        exit_code: Option<i32>,
        issue: Option<String>,
    ) -> Result<bool> {
        let complete = issue.is_none();
        self.prepare_completion(daemon, id, complete).await;
        let connections = self.executions.connections().await;
        let recorded = (self.record_execution_completion(id, kind, exit_code, issue)).await?;
        (self.follow_completion(daemon, id, connections, recorded)).await;
        Ok(complete)
    }

    /// Before the end of execution `id` is recorded, release its leases
    /// once its processes are proven stopped, so a demo that replaces it
    /// waits for them.
    pub async fn prepare_completion(&self, daemon: &dyn Daemon, id: &ExecutionId, complete: bool) {
        if complete {
            daemon.leases().release_execution_leases(id).await;
        }
    }

    pub async fn follow_completion(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        connections: Connections<'_>,
        recorded: completion::Completed,
    ) {
        self.follow_up(daemon, recorded.before_disconnect).await;
        if connections.disconnect(id).await {
            self.follow_up(daemon, FollowUps::wake_queue()).await;
        }
        self.follow_up(daemon, recorded.wakes.and(recorded.after_disconnect))
            .await;
    }

    /// Restore the connection of a wrapper that kept its command running while
    /// the daemon was away. The record, the scope token issued at launch and
    /// the wrapper and child identities must all match.
    pub async fn reattach_execution(
        &self,
        daemon: &dyn Daemon,
        request: &Reattach,
    ) -> Result<ReattachedExecution, ReattachFailure> {
        refuse_unless(
            process::alive(&request.wrapper)?,
            "execution wrapper is no longer alive",
        )?;
        let mut connections = self.executions.connections().await;
        // The wrapper tries again once the connection it lost ends here.
        if connections.is_connected(&request.execution) {
            return Err(anyhow::anyhow!("execution is already connected").into());
        }
        // Once reconciliation marked it unknown, it reattaches to its
        // recorded stop.
        if connections.is_unrecorded(&request.execution) {
            return Err(anyhow::anyhow!("its unrecorded end awaits reconciliation").into());
        }
        let Reattachment {
            space: workspace_id,
            agent_execution,
            narrowing,
            phase,
        } = self.authorize_reattachment(request).await?;
        let space = daemon.spaces().space_by_id(&workspace_id).await?;
        // Before protection can know the agent again and save a new stop.
        // A wrapper awaiting a restore has received its stop and paused.
        let waiting = match request.awaiting_restore {
            None => {
                (self.discard_undelivered_stop(daemon, &space, &request.execution)).await;
                None
            }
            Some(_) => Some(self.record_unheard_pause(daemon, &request.execution).await),
        };
        // A stopped agent stays stopped until its restore.
        let stop = connections
            .connect(
                &request.execution,
                ExecutionKind::Command,
                &space.id,
                request.scope_token.clone(),
                agent_execution,
                request.awaiting_restore.is_some(),
            )
            .await;
        drop(connections);
        // A restore whose agent runs again ended, even if the previous daemon
        // stopped before removing it.
        if request.awaiting_restore.is_none() {
            self.remove_restore(&request.execution).await;
            self.forget_agent_stop(&request.execution).await;
        }
        if let Some(name) = &request.agent {
            let agent = shoal_protocol::executions::TrackedAgent {
                name: name.clone(),
                model: request.model.clone(),
                mode: (request.mode.clone()).unwrap_or(crate::config::modes::ModeName::DEFAULT),
                // What its launch recorded, which a reattaching wrapper
                // cannot change.
                narrowing,
                new_session: None,
            };
            // Before the agent is tracked, which lets a request stop it on
            // this connection for a restart the reset must leave alone.
            let begun = self.restart_attempt(&request.execution).await;
            self.track_agent(
                daemon,
                &request.execution,
                &agent,
                &space.id,
                &space.name,
                request.recover,
                Duration::from_millis(request.running_ms),
            )
            .await;
            match &request.awaiting_restore {
                Some(protection) => {
                    let protection = protection.clone();
                    self.await_agent_restore(daemon, &request.execution, protection)
                        .await
                }
                None => {
                    (self.restart_undelivered(daemon, &space.id, &request.execution, begun)).await;
                }
            }
        }
        // The previous daemon asked it to stop, which its wrapper may not
        // have received; it ignores a stop once it reported its exit.
        let stopping = match phase {
            ExecutionState::Stopping => self.stop_request(&request.execution).await,
            _ => None,
        };
        if stopping.is_some() {
            let connections = self.executions.connections().await;
            connections.ask_to_stop(&request.execution).await?;
        }
        self.follow_up(daemon, FollowUps::call(Call::Touch(space.id.clone())))
            .await;
        // The reports its hooks left while the daemon was away wait for it.
        self.follow_up(daemon, FollowUps::wake(Wake::LostReports))
            .await;
        Ok(ReattachedExecution {
            space,
            stop,
            stopping,
            waiting,
        })
    }

    /// Check a reattaching wrapper against its execution record and the scope
    /// token issued at launch, then mark the execution connected again. The
    /// caller holds the connections lock until it connects the wrapper, so
    /// no other wrapper connects in between.
    async fn authorize_reattachment(
        &self,
        request: &Reattach,
    ) -> Result<Reattachment, ReattachFailure> {
        let request = request.clone();
        (self.store)
            .write(move |tx| Ok(check_reattachment(tx, &request)))
            .await?
    }

    /// A reattaching wrapper still runs its command, so a stop the previous
    /// daemon saved but never delivered no longer describes the agent.
    async fn discard_undelivered_stop(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &Space,
        execution: &ExecutionId,
    ) {
        let id = execution.clone();
        let discarded = self.write_saved(daemon, move |tx| {
            crate::saved_agents::rows::discard_undelivered(tx, &id)
        });
        match discarded.await {
            Ok(true) => {
                log!(
                    "discarded an undelivered stop for execution {execution} in {}",
                    &space.name
                );
            }
            Ok(false) => {}
            Err(error) => {
                log!("undelivered stop for execution {execution} not discarded: {error:#}")
            }
        }
    }

    /// A reattaching wrapper holds its agent paused, though the previous
    /// daemon may have gone before it heard the pause: the record the stop
    /// saved then shows the agent stopped, so no update waits for it, and
    /// the connection records the pause the previous daemon did not.
    async fn record_unheard_pause(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        execution: &ExecutionId,
    ) -> decide::EarlierPause {
        let id = execution.clone();
        let recorded = self.write_saved(daemon, move |tx| {
            crate::saved_agents::rows::paused_unheard(tx, &id)
        });
        match recorded.await {
            Ok(true) => decide::EarlierPause::Unheard,
            Ok(false) => decide::EarlierPause::Recorded,
            Err(error) => {
                log!("pause of reattached execution {execution} not recorded: {error:#}");
                decide::EarlierPause::Recorded
            }
        }
    }

    /// Drop a wrapper's connection without recording completion, so its
    /// execution awaits reattachment.
    pub async fn detach_execution(&self, daemon: &dyn crate::daemon::Daemon, id: &ExecutionId) {
        if self.executions.disconnect(id).await {
            self.follow_up(daemon, FollowUps::wake_queue()).await;
        }
    }

    /// Drop the connection of `id`, whose end the store did not record, and
    /// leave its execution to reconciliation rather than to a wrapper that
    /// may never report the end again.
    pub async fn leave_unrecorded(&self, daemon: &dyn Daemon, id: &ExecutionId) {
        log!("the end of execution {id} was not recorded; reconciliation takes it over");
        let connections = self.executions.connections().await;
        if connections.leave_unrecorded(id).await {
            self.follow_up(daemon, FollowUps::wake_queue()).await;
        }
        (self.follow_up(daemon, FollowUps::wake(Wake::ExecutionUnknown))).await;
    }

    async fn execution_completion_issue(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        scan: Option<Result<process::Scan>>,
    ) -> Result<Option<String>> {
        let scan = match scan {
            Some(Ok(scan)) => scan,
            Some(Err(error)) => return Ok(Some(format!("process inventory failed: {error:#}"))),
            None => {
                return Ok(Some(
                    "wrapper disconnected without reporting its exit".into(),
                ));
            }
        };
        let execution = shoal_store::find_execution(&self.store.state(), id)?;
        let Some(execution) = execution else {
            return Ok(Some("execution record is missing".into()));
        };
        Ok(
            match self.inspect_execution(daemon, &execution, &scan).await {
                Ok(processes) => processes.completion_issue(),
                Err(error) => Some(format!("process inspection failed: {error:#}")),
            },
        )
    }

    /// The record of the execution `id`, while it exists.
    pub async fn execution(&self, id: &ExecutionId) -> Result<Option<Execution>> {
        let id = id.to_owned();
        shoal_store::find_execution(&self.store.state(), &id)
    }

    /// The scope token the commands of the execution `id` act under.
    pub async fn execution_scope_token(&self, id: &ExecutionId) -> Result<ScopeToken> {
        let registration = registrations::get(&self.store.state(), id);
        (registration.scope_token).context("the execution has no scope token")
    }

    /// Combine the process evidence of `execution` from `scan`.
    pub async fn inspect_execution(
        &self,
        daemon: &dyn Daemon,
        execution: &Execution,
        scan: &process::Scan,
    ) -> Result<Processes> {
        let directory = match self.recorded_worktree_path(&execution.id) {
            Some(path) => path,
            None => {
                let space = daemon.spaces().space_by_id(&execution.space_id).await?;
                self.space_directory(daemon, &space).await?
            }
        };
        let agents = self.agent_wrappers().await?;
        Processes::inspect(execution, &directory, scan, &agents).await
    }

    /// The wrappers of the executions that run agents, each of which owns
    /// its agent wherever the process that started it runs.
    pub async fn agent_wrappers(&self) -> Result<Vec<process::Identity>> {
        Ok(shoal_store::agent_wrappers(&self.store.state()))
    }

    /// What the agents of executions run now, which is theirs wherever the
    /// process that started them runs.
    pub async fn agent_trees(&self) -> Result<process::AgentTrees> {
        process::AgentTrees::of(&self.agent_wrappers().await?).await
    }

    /// Delete an execution record whose processes the caller proved stopped.
    pub async fn forget_execution(&self, daemon: &dyn Daemon, id: &ExecutionId) -> Result<()> {
        // A demo's viewer spawning meanwhile waits, then finds no record to
        // join and stops itself.
        let spawning = daemon.viewers().viewer_spawn_lock(id);
        let _spawning = spawning.lock().await;
        daemon.viewers().retire_execution_viewer(id).await?;
        self.keep_stopped_turn(daemon, id, None).await;
        daemon.leases().release_execution_leases(id).await;
        // Before its record and its demo's session go, so a start waiting on
        // the demo it never ran learns so, as on the wrapper's own end.
        daemon.demos().demo_execution_ending(id).await;
        self.delete_execution_record(daemon, id).await
    }
}

/// The executions, with their spaces, other than `own`, which a setup in
/// their space leaves running, of the space `space` or of every space.
pub fn other_executions(
    state: &State,
    space: Option<&SpaceId>,
    own: Option<&ExecutionId>,
) -> Vec<(SpaceId, ExecutionId)> {
    (shoal_store::executions::all(state).into_iter())
        .filter(|execution| space.is_none_or(|space| execution.space_id == *space))
        .filter(|execution| own != Some(&execution.id))
        .map(|execution| (execution.space_id.clone(), execution.id.clone()))
        .collect()
}

/// The executions other than `own` that run in the worktree `worktree`,
/// which a setup there leaves running.
fn executions_in(
    state: &State,
    worktree: &WorktreeId,
    own: Option<&ExecutionId>,
) -> Vec<ExecutionId> {
    (shoal_store::executions::all(state).into_iter())
        .filter(|execution| execution.details.worktree_id.as_ref() == Some(worktree))
        .filter(|execution| own != Some(&execution.id))
        .map(|execution| execution.id.clone())
        .collect()
}

/// Delete the executions of the space `id`, and the queue entries that
/// restore or opened them, as its kind changes under it.
pub fn forget_space(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    for execution in shoal_store::executions(&tx.state(), id)? {
        lifecycle::forget(tx, &execution.id, None)?;
    }
    let state = tx.state();
    let entries = shoal_store::agent_queue::of_space(&state, id).into_iter();
    let ids: Vec<_> = entries.map(|entry| entry.id.clone()).collect();
    crate::queue::store::remove_entries(tx, &ids)?;
    Ok(())
}

/// Delete the executions of the space `id` that run no agent.
pub fn forget_commands(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let commands = shoal_store::executions(&tx.state(), id)?.into_iter();
    for command in commands.filter(|execution| execution.agent.is_none()) {
        lifecycle::forget(tx, &command.id, None)?;
    }
    Ok(())
}

/// The recorded executions that run an agent.
pub fn agent_executions(state: &State) -> Result<Vec<Execution>> {
    let executions = shoal_store::all_executions(state)?.into_iter();
    Ok(executions
        .filter(|execution| execution.agent.is_some())
        .collect())
}

/// The executions of the space `id` that run an agent, other than those
/// whose restore waits in the queue, which run none yet.
pub fn running_agents(state: &State, id: &SpaceId) -> Result<Vec<ExecutionId>> {
    let agents = unrestored_agents(state, &Among::new([id]))?.into_iter();
    Ok(agents.map(|execution| execution.id).collect())
}

/// The states of the executions [`running_agents`] lists, of each space
/// `among` covers that has any.
pub fn agent_states(
    state: &State,
    among: &Among,
) -> Result<HashMap<SpaceId, Vec<crate::state::ExecutionState>>> {
    let mut states: HashMap<SpaceId, Vec<_>> = HashMap::new();
    for execution in unrestored_agents(state, among)? {
        states
            .entry(execution.space_id)
            .or_default()
            .push(execution.state);
    }
    Ok(states)
}

/// The executions [`running_agents`] lists, of the spaces `among` covers.
fn unrestored_agents(state: &State, among: &Among) -> Result<Vec<Execution>> {
    let restoring: HashSet<&ExecutionId> = (shoal_store::agent_queue::all(state).into_iter())
        .filter(|entry| entry.state == shoal_store::agent_queue::EntryState::Queued)
        .filter_map(|entry| entry.execution())
        .collect();
    Ok((shoal_store::executions_among(state, among)?.into_iter())
        .filter(|execution| execution.agent.is_some() && !restoring.contains(&execution.id))
        .collect())
}

/// The agent execution `id` runs, when it runs one.
pub fn execution_agent(state: &State, id: &ExecutionId) -> Option<crate::agent::Agent> {
    records::get(state, id).and_then(|record| record.agent)
}

/// Check `request` against the execution record and the scope token
/// issued at launch in `tx`, and mark the execution connected again.
fn check_reattachment(tx: &Write<'_>, request: &Reattach) -> Result<Reattachment, ReattachFailure> {
    let Some(execution) = shoal_store::find_execution(&tx.state(), &request.execution)? else {
        return Err(ReattachFailure::refused("execution record is missing"));
    };
    let registrations::Registration {
        scope_token: token,
        agent_execution,
        ..
    } = registrations::get(&tx.state(), &request.execution);
    refuse_unless(
        token.as_ref() == Some(&request.scope_token),
        "execution scope token does not match",
    )?;
    refuse_unless(
        reattaching_identity_matches(&execution, request),
        "execution process identity does not match its record",
    )?;
    // Its writes fail only as the transaction commits, so its errors are
    // the record's.
    let phase =
        lifecycle::mark_reattached(tx, &request.execution).map_err(ReattachFailure::Refused)?;
    Ok(Reattachment {
        space: execution.space_id,
        agent_execution,
        narrowing: execution.narrowing,
        phase,
    })
}

/// Whether a reattaching wrapper is the one the record names. One awaiting a
/// restore also matches once the daemon has forgotten its stopped child.
fn reattaching_identity_matches(execution: &Execution, request: &Reattach) -> bool {
    let child_matches =
        execution.child == request.child && execution.group_id == Some(request.group_id);
    // A wrapper waiting to restore its agent, or between a demo's runs,
    // names a child the daemon may have forgotten once it proved it stopped.
    let child_forgotten = execution.child.is_none()
        && execution.group_id.is_none()
        && (request.awaiting_restore.is_some() || request.between_runs);
    execution.wrapper.as_ref() == Some(&request.wrapper) && (child_matches || child_forgotten)
}

/// Record `child`, leading the process group `group_id`, as the child of
/// the execution `id`, which registered none yet.
pub(crate) fn record_child(
    tx: &Write<'_>,
    records: &dyn crate::daemon::Records,
    id: &ExecutionId,
    child: Option<Identity>,
    group_id: u32,
) -> Result<()> {
    ensure!(
        group_id > 1 && group_id <= i32::MAX as u32,
        "invalid execution process group"
    );
    ensure!(
        child.as_ref().is_none_or(|child| child.pid == group_id),
        "child must lead its execution process group"
    );
    let unregistered =
        records::get(&tx.state(), id).is_some_and(|record| record.group_id.is_none());
    ensure!(
        unregistered,
        "execution already registered or no longer exists"
    );
    records::update(tx, id, |record| {
        record.child = child;
        record.group_id = Some(group_id);
    });
    records.demos().mark_demo_run(tx, id)?;
    // A restored agent takes over the slot its restore kept.
    let restore = crate::queue::store::restore_of(&tx.state(), id);
    crate::queue::store::remove_entries(tx, restore.as_slice())?;
    Ok(())
}

#[cfg(test)]
mod tests;
