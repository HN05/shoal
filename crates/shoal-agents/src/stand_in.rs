//! The service over stand-ins for the rest of the daemon, which the agents'
//! tests build. Each interface is `Absent` unless some test reaches it, and
//! a stand-in offers only the methods tests reach.
mod alerts;
mod approval_records;
mod approvals;
mod attestations;
mod chats;
pub(crate) mod completions;
mod conversions;
mod demo_records;
mod demos;
mod edit_records;
mod elsewhere;
mod fixture;
mod handovers;
pub(crate) mod herdr;
mod hooks;
mod job_records;
mod job_stops;
mod jobs;
mod leases;
mod lifecycles;
mod link_records;
mod links;
mod memory;
mod permissions;
mod pool;
mod ranking;
mod removals;
mod repositories;
mod review_records;
mod runners;
mod scope;
mod scope_records;
mod settings;
mod setup_records;
mod skills;
mod space_records;
mod spaces;
mod terminals;
mod thread_records;
mod turns;
mod usage;
mod viewers;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsString,
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result};
use shoal_core::config::{Effective, repo::ConfigLayers};
use shoal_daemon_base::{Absent, alerts::AlertKind};
use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    agent::Agent,
    model::{Repository, Space},
    scope_tokens::ScopeToken,
    space_names::SpaceSelector,
    state::WorkspaceState,
};

use crate::{Agents, daemon::*};

pub(crate) use fixture::{Fixture, background_command};

/// The alerts `state` records for the user, oldest first, each by its kind,
/// the space it names and its message.
pub(crate) fn user_alerts(state: &shoal_store::State) -> Vec<(AlertKind, Option<SpaceId>, String)> {
    (shoal_daemon_base::alerts::of_recipient(state, None).into_iter())
        .map(|kept| {
            (
                kept.kind(),
                kept.space_id.clone(),
                kept.message().to_owned(),
            )
        })
        .collect()
}

/// One install of an AI tool's skills.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum InstalledSkills {
    /// For a launch of the agent, whose processes receive the environment.
    Launch(Agent, BTreeMap<String, OsString>),
    /// In the directory the agent's tool read when it launched.
    In(Agent, shoal_core::ai::SkillDirectory),
}

/// What the fixture records of the rest of the daemon, which its own
/// stand-ins read and its tests inspect.
#[derive(Clone, Default)]
pub(crate) struct Recorded(Arc<State>);

impl std::ops::Deref for Recorded {
    type Target = State;

    fn deref(&self) -> &State {
        &self.0
    }
}

#[derive(Default)]
pub(crate) struct State {
    /// Each repository's layers over the global config, none for one a
    /// test gave none.
    repository_layers: Mutex<HashMap<RepositoryId, ConfigLayers>>,
    pub(crate) spaces: Mutex<Vec<Space>>,
    /// The registered repositories.
    repositories: Mutex<Vec<Repository>>,
    /// The skills each install was for.
    pub(crate) installed_skills: Mutex<Vec<InstalledSkills>>,
    /// What the alerts told, by kind.
    pub(crate) notified: Mutex<Vec<(AlertKind, String)>>,
    /// The spaces whose agents ran as each alert recorded in a write says.
    pub(crate) running_told: Mutex<Vec<(AlertKind, Vec<SpaceId>)>>,
    /// The profiles Shoal switched each space's agent to.
    pub(crate) switched: Mutex<Vec<(SpaceId, Agent, shoal_core::agent_tiers::Continues)>>,
    /// The failed state reports, each with the space it named.
    pub(crate) state_failures: Mutex<Vec<(SpaceSelector, String)>>,
    /// The spaces an update waits for.
    pub(crate) updated: Mutex<Vec<SpaceId>>,
    /// The spaces whose wake was asked after, each with the execution whose
    /// hook makes it otherwise.
    pub(crate) wakes_asked: Mutex<Vec<(SpaceId, Option<ExecutionId>)>>,
    pub(crate) check_reopen_gate: std::sync::atomic::AtomicBool,
    pub(crate) reopened: Mutex<Vec<(SpaceId, usize)>>,
    pub(crate) settled: Mutex<Vec<SpaceId>>,
    /// The spaces a recorded move takes.
    pub(crate) moving: Mutex<HashSet<SpaceId>>,
    /// The spaces whose new worktrees wait for a seed build.
    pub(crate) awaiting_seed: Mutex<HashSet<SpaceId>>,
    /// What the commands of each space need of the caches they name.
    pub(crate) command_needs: Mutex<HashMap<SpaceId, crate::queue::cache_needs::CacheNeeds>>,
    /// The spaces whose worktrees took warmed outputs, with the caches.
    pub(crate) took_warmed: tokio::sync::watch::Sender<Vec<(SpaceId, Vec<String>)>>,
    /// Whether taking warmed outputs lasts until a test ends it.
    pub(crate) holds_takes: tokio::sync::watch::Sender<bool>,
    /// The workspaces a preparation runs in.
    pub(crate) preparing: Mutex<HashSet<SpaceId>>,
    /// What the preparations of spaces wait for.
    pub(crate) preparation_waits: Mutex<HashMap<SpaceId, crate::model::PreparationWait>>,
    /// The spaces a removal holds.
    pub(crate) removing: Mutex<HashSet<SpaceId>>,
    pub(crate) completion_calls: Mutex<Vec<(&'static str, bool)>>,
    pub(crate) fail_release: std::sync::atomic::AtomicBool,
    /// The spaces whose agents' turns usage was asked to read.
    pub(crate) turns_read: Mutex<Vec<SpaceId>>,
    /// The spaces whose ended agents usage was asked to read.
    pub(crate) exits_read: Mutex<Vec<SpaceId>>,
    /// The service's store, which the workspaces' lifecycles live in.
    store: Mutex<Option<shoal_store::Store>>,
    /// The service, whose global config the settings resolve under and
    /// whose waiting entries the queue's rank reads.
    agents: Mutex<std::sync::Weak<Agents>>,
    /// The daemon of stand-ins the fixture runs the service over.
    daemon: Mutex<std::sync::Weak<Supplied>>,
    /// Whether this machine hands its spaces over, as one joined to a hub.
    pub(crate) hands_over: std::sync::atomic::AtomicBool,
    /// The spaces each hand-over took.
    pub(crate) handings: Mutex<Vec<shoal_protocol::hub::packages::Handing>>,
    /// Why the machine left at each hand-over.
    pub(crate) leavings: Mutex<Vec<shoal_protocol::hub::packages::Leaving>>,
    /// The spaces each shutdown's announcement to the hub left out, and
    /// those it named as having something to do.
    pub(crate) shutdowns: Mutex<Vec<HashSet<SpaceId>>>,
    /// The keys typed into each place, in order.
    pub(crate) typed: Mutex<Vec<(shoal_protocol::sessions::Origin, String)>>,
    /// The executions the demos heard end.
    pub(crate) demo_executions_ended: Mutex<Vec<ExecutionId>>,
    /// What each stop of every CI job, to rerun, was for.
    pub(crate) job_stops: Mutex<Vec<String>>,
    /// Where the next hand-over says the spaces went.
    pub(crate) handed: Mutex<Vec<(Space, shoal_protocol::hub::packages::Handed)>>,
    /// Told as each hand-over starts sending.
    pub(crate) handing_started: tokio::sync::Notify,
    /// A hand-over that started sending ends only while a test holds no
    /// write lock on it.
    pub(crate) handing_gate: tokio::sync::RwLock<()>,
    /// How often the machine told the hub it stays.
    pub(crate) stays: std::sync::atomic::AtomicUsize,
    /// The running leases asleep agents hold, which memory pressure stops.
    pub(crate) asleep_leases: std::sync::atomic::AtomicUsize,
    /// The spaces that watch an open PR.
    pub(crate) open_prs: Mutex<HashSet<SpaceId>>,
    /// The run of each runner started, with the first arrival its
    /// admission keeps.
    pub(crate) runner_starts:
        Mutex<Vec<(shoal_ids::run_ids::RunId, Option<crate::time::UnixTime>)>>,
    /// Whether a runner fails to start.
    pub(crate) fail_runners: std::sync::atomic::AtomicBool,
    /// Whether reading a space's variables fails.
    pub(crate) fail_space_environment: std::sync::atomic::AtomicBool,
    /// The spaces with a space below them, reached through another machine,
    /// whose reports reach them.
    pub(crate) awaiting_elsewhere: Mutex<HashSet<SpaceId>>,
    /// The spaces here below each space through spaces on other machines.
    pub(crate) reached_elsewhere: Mutex<HashMap<SpaceId, Vec<SpaceId>>>,
    /// Whether the machine does not reach the hub.
    pub(crate) hub_out_of_reach: std::sync::atomic::AtomicBool,
    /// The spaces the hub's directory lists on other machines and in its
    /// pool, and those other machines claim; none while the machine is in
    /// no hub.
    pub(crate) spaces_away: Mutex<Option<shoal_protocol::hub::directory::SpacesAway>>,
    /// The spaces the directory lists done on other machines whose machine
    /// says they moved past their completion's HEAD.
    pub(crate) moved_past_done: Mutex<HashSet<SpaceId>>,
    /// The spaces with a thread that waits for its holder.
    pub(crate) waiting_threads: Mutex<HashSet<SpaceId>>,
    /// The spaces with a question or request that waits for its holder.
    pub(crate) asked_threads: Mutex<HashSet<SpaceId>>,
    /// What each space's agent is told of the pending review it writes.
    pub(crate) pending_reviews: Mutex<HashMap<SpaceId, String>>,
    /// The canonical number of the thread each space's agent works for.
    pub(crate) current_threads: Mutex<HashMap<SpaceId, shoal_protocol::item_numbers::ItemNumber>>,
    /// The spaces with a request that waits for a decision.
    pub(crate) pending_requests: Mutex<HashSet<SpaceId>>,
    /// The spaces a CI job runs in.
    pub(crate) job_spaces: Mutex<HashSet<SpaceId>>,
    /// The pooled starts a test has the hub offer this machine.
    pub(crate) pool_offers: Mutex<Vec<crate::queue::pooled::PooledOffer>>,
    /// The claims of pooled starts this machine holds, the bids its
    /// admission made among them.
    pub(crate) pool_claims: Mutex<Vec<crate::queue::pooled::PoolClaim>>,
    /// Whether each bid of a pooled start, by its space, displaces.
    pub(crate) pool_bids: Mutex<HashMap<SpaceId, bool>>,
    /// The CI jobs protection may stop, each until it stops.
    pub(crate) running_jobs: Mutex<Vec<shoal_schedule::stopping::RunningJob>>,
    /// The scope tokens of the chats.
    chat_tokens: Mutex<HashMap<SpaceId, ScopeToken>>,
    /// The checks commands attested.
    pub(crate) attested: Mutex<Vec<shoal_daemon_base::attestations::Attestable>>,
    /// The commit a run that starts now attests, once a test sets one.
    pub(crate) attested_head: Mutex<Option<shoal_refs::CommitId>>,
}

impl Recorded {
    fn find(&self, id: &SpaceId) -> Option<Space> {
        let spaces = self.spaces.lock().unwrap();
        spaces.iter().find(|space| space.id == *id).cloned()
    }

    /// Read and write the workspaces' lifecycles through the store of
    /// `agents`, as the daemon does through its own, and rank its queue.
    fn use_service(&self, agents: &Arc<Agents>) {
        *self.store.lock().unwrap() = Some(agents.store.clone());
        *self.agents.lock().unwrap() = Arc::downgrade(agents);
    }

    fn observe_completion(&self, call: &'static str) {
        let locked = self.service().executions.connections_locked();
        self.completion_calls.lock().unwrap().push((call, locked));
    }

    fn service(&self) -> Arc<Agents> {
        let agents = self.agents.lock().unwrap().upgrade();
        agents.expect("the fixture gives the stand-in its service")
    }

    /// The daemon of stand-ins the fixture runs the service over.
    fn daemon(&self) -> Arc<Supplied> {
        let daemon = self.daemon.lock().unwrap().upgrade();
        daemon.expect("the fixture gives the stand-in its daemon")
    }

    /// The settings of a space of `repository`, or of none.
    fn settings(&self, repository: Option<&RepositoryId>) -> Result<Effective> {
        let layers = self.repository_layers.lock().unwrap();
        let layers = repository.and_then(|id| layers.get(id)).cloned();
        (self.service().config.current()).resolve(&layers.unwrap_or_default())
    }

    /// The service's store.
    fn store(&self) -> shoal_store::Store {
        let store = self.store.lock().unwrap();
        store
            .clone()
            .expect("the fixture gives the stand-in its store")
    }

    /// Record `state` as the workspace `id`'s, with `error`.
    async fn record_state(
        &self,
        id: &SpaceId,
        state: WorkspaceState,
        error: Option<String>,
    ) -> Result<()> {
        let id = id.to_owned();
        let store = self.store();
        store
            .write(move |tx| {
                shoal_store::test_support::lifecycles::put_workspace_with(
                    tx,
                    &id,
                    state,
                    error.as_deref(),
                )
            })
            .await
    }

    fn selected(&self, selector: &SpaceSelector) -> Result<Space> {
        let id = (selector.given_id()).with_context(|| format!("{NOT_HERE}: {selector}"))?;
        self.find(id).with_context(|| format!("{NOT_HERE}: {id}"))
    }
}

/// What a test reached that the stand-in does not record.
const NOT_HERE: &str = "the agents' stand-in has no such space";

/// One stand-in per interface the agents take of the rest of the daemon
/// and of its records.
pub(crate) struct Supplied {
    spaces: Box<dyn Spaces>,
    chats: Box<dyn Chats>,
    completions: Box<dyn Completions>,
    processes: Box<dyn Processes>,
    hooks: Box<dyn Hooks>,
    checkpoints: Box<dyn Checkpoints>,
    lifecycles: Box<dyn Lifecycles>,
    openings: Box<dyn Openings>,
    conversions: Box<dyn Conversions>,
    merges: Box<dyn Merges>,
    turns: Box<dyn Turns>,
    usage: Box<dyn Usage>,
    repositories: Box<dyn Repositories>,
    settings: Box<dyn Settings>,
    alerts: Box<dyn Alerts>,
    approvals: Box<dyn Approvals>,
    scope: Box<dyn Scope>,
    permissions: Box<dyn Permissions>,
    demos: Box<dyn Demos>,
    viewers: Box<dyn Viewers>,
    terminals: Box<dyn Terminals>,
    links: Box<dyn Links>,
    jobs: Box<dyn Jobs>,
    job_admission: Box<dyn JobAdmission>,
    job_stops: Box<dyn JobStops>,
    leases: Box<dyn Leases>,
    memory: Box<dyn Memory>,
    handovers: Box<dyn Handovers>,
    elsewhere: Box<dyn Elsewhere>,
    ranking: Box<dyn Ranking>,
    pool: Box<dyn Pool>,
    skills: Box<dyn Skills>,
    attestations: Box<dyn Attestations>,
    runners: Box<dyn Runners>,
    preparations: Arc<dyn Preparations>,
}

impl Supplied {
    /// The fixture's own stand-ins for what its tests reach, and `Absent`
    /// for the rest.
    fn recorded(recorded: &Recorded) -> Self {
        Self {
            spaces: Box::new(recorded.clone()),
            chats: Box::new(recorded.clone()),
            completions: Box::new(recorded.clone()),
            processes: Box::new(Absent),
            hooks: Box::new(recorded.clone()),
            checkpoints: Box::new(Absent),
            lifecycles: Box::new(recorded.clone()),
            openings: Box::new(Absent),
            conversions: Box::new(recorded.clone()),
            merges: Box::new(Absent),
            turns: Box::new(recorded.clone()),
            usage: Box::new(recorded.clone()),
            repositories: Box::new(recorded.clone()),
            settings: Box::new(recorded.clone()),
            alerts: Box::new(recorded.clone()),
            approvals: Box::new(recorded.clone()),
            scope: Box::new(recorded.clone()),
            permissions: Box::new(recorded.clone()),
            demos: Box::new(recorded.clone()),
            viewers: Box::new(recorded.clone()),
            terminals: Box::new(recorded.clone()),
            links: Box::new(recorded.clone()),
            jobs: Box::new(recorded.clone()),
            job_admission: Box::new(Absent),
            job_stops: Box::new(recorded.clone()),
            leases: Box::new(recorded.clone()),
            memory: Box::new(recorded.clone()),
            handovers: Box::new(recorded.clone()),
            elsewhere: Box::new(recorded.clone()),
            ranking: Box::new(recorded.clone()),
            pool: Box::new(recorded.clone()),
            skills: Box::new(recorded.clone()),
            attestations: Box::new(recorded.clone()),
            runners: Box::new(recorded.clone()),
            preparations: Arc::new(Absent),
        }
    }
}

impl Daemon for Supplied {
    fn spaces(&self) -> &dyn Spaces {
        &*self.spaces
    }

    fn chats(&self) -> &dyn Chats {
        &*self.chats
    }

    fn completions(&self) -> &dyn Completions {
        &*self.completions
    }

    fn processes(&self) -> &dyn Processes {
        &*self.processes
    }

    fn hooks(&self) -> &dyn Hooks {
        &*self.hooks
    }

    fn checkpoints(&self) -> &dyn Checkpoints {
        &*self.checkpoints
    }

    fn lifecycles(&self) -> &dyn Lifecycles {
        &*self.lifecycles
    }

    fn openings(&self) -> &dyn Openings {
        &*self.openings
    }

    fn conversions(&self) -> &dyn Conversions {
        &*self.conversions
    }

    fn merges(&self) -> &dyn Merges {
        &*self.merges
    }

    fn turns(&self) -> &dyn Turns {
        &*self.turns
    }

    fn usage(&self) -> &dyn Usage {
        &*self.usage
    }

    fn repositories(&self) -> &dyn Repositories {
        &*self.repositories
    }

    fn settings(&self) -> &dyn Settings {
        &*self.settings
    }

    fn alerts(&self) -> &dyn Alerts {
        &*self.alerts
    }

    fn approvals(&self) -> &dyn Approvals {
        &*self.approvals
    }

    fn scope(&self) -> &dyn Scope {
        &*self.scope
    }

    fn permissions(&self) -> &dyn Permissions {
        &*self.permissions
    }

    fn demos(&self) -> &dyn Demos {
        &*self.demos
    }

    fn viewers(&self) -> &dyn Viewers {
        &*self.viewers
    }

    fn terminals(&self) -> &dyn Terminals {
        &*self.terminals
    }

    fn links(&self) -> &dyn Links {
        &*self.links
    }

    fn jobs(&self) -> &dyn Jobs {
        &*self.jobs
    }

    fn job_admission(&self) -> &dyn JobAdmission {
        &*self.job_admission
    }

    fn job_stops(&self) -> &dyn JobStops {
        &*self.job_stops
    }

    fn leases(&self) -> &dyn Leases {
        &*self.leases
    }

    fn memory(&self) -> &dyn Memory {
        &*self.memory
    }

    fn handovers(&self) -> &dyn Handovers {
        &*self.handovers
    }

    fn elsewhere(&self) -> &dyn Elsewhere {
        &*self.elsewhere
    }

    fn ranking(&self) -> &dyn Ranking {
        &*self.ranking
    }

    fn pool(&self) -> &dyn Pool {
        &*self.pool
    }

    fn skills(&self) -> &dyn Skills {
        &*self.skills
    }

    fn attestations(&self) -> &dyn Attestations {
        &*self.attestations
    }

    fn runners(&self) -> &dyn Runners {
        &*self.runners
    }

    fn preparations(self: Arc<Self>) -> Arc<dyn Preparations> {
        self.preparations.clone()
    }
}

/// One stand-in per interface the agents take of other subsystems'
/// records.
pub(crate) struct SuppliedRecords {
    spaces: Box<dyn SpaceRecords>,
    setups: Box<dyn SetupRecords>,
    links: Box<dyn LinkRecords>,
    demos: Box<dyn DemoRecords>,
    leases: Box<dyn LeaseRecords>,
    jobs: Box<dyn JobRecords>,
    changes: Box<dyn EditRecords>,
    scope: Box<dyn ScopeRecords>,
    approvals: Box<dyn ApprovalRecords>,
    threads: Box<dyn ThreadRecords>,
    pool: Box<dyn PoolRecords>,
    usage: Box<dyn UsageRecords>,
    reviews: Box<dyn ReviewRecords>,
}

impl SuppliedRecords {
    /// The fixture's own stand-ins for what its tests reach, and `Absent`
    /// for the rest.
    pub(crate) fn recorded(recorded: &Recorded) -> Self {
        Self {
            spaces: Box::new(recorded.clone()),
            setups: Box::new(recorded.clone()),
            links: Box::new(recorded.clone()),
            demos: Box::new(recorded.clone()),
            leases: Box::new(recorded.clone()),
            jobs: Box::new(recorded.clone()),
            changes: Box::new(recorded.clone()),
            scope: Box::new(recorded.clone()),
            approvals: Box::new(recorded.clone()),
            threads: Box::new(recorded.clone()),
            pool: Box::new(recorded.clone()),
            usage: Box::new(recorded.clone()),
            reviews: Box::new(recorded.clone()),
        }
    }
}

impl Records for SuppliedRecords {
    fn spaces(&self) -> &dyn SpaceRecords {
        &*self.spaces
    }

    fn setups(&self) -> &dyn SetupRecords {
        &*self.setups
    }

    fn links(&self) -> &dyn LinkRecords {
        &*self.links
    }

    fn demos(&self) -> &dyn DemoRecords {
        &*self.demos
    }

    fn leases(&self) -> &dyn LeaseRecords {
        &*self.leases
    }

    fn jobs(&self) -> &dyn JobRecords {
        &*self.jobs
    }

    fn edits(&self) -> &dyn EditRecords {
        &*self.changes
    }

    fn scope(&self) -> &dyn ScopeRecords {
        &*self.scope
    }

    fn approvals(&self) -> &dyn ApprovalRecords {
        &*self.approvals
    }

    fn threads(&self) -> &dyn ThreadRecords {
        &*self.threads
    }

    fn pool(&self) -> &dyn PoolRecords {
        &*self.pool
    }

    fn usage(&self) -> &dyn UsageRecords {
        &*self.usage
    }

    fn reviews(&self) -> &dyn ReviewRecords {
        &*self.reviews
    }
}
