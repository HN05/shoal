//! What the hub needs of the rest of the daemon, which [`Manager`] gives
//! it.
use shoal_daemon_base::callers::reach::{Need, Question, Reach};
use shoal_spaces::worktree_numbers;
use shoal_store::{
    Key, Read, State, Write,
    space_records::SpaceKind,
    watches::{Interest, Route},
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::{AlertKind, NewAlert};
use shoal_daemon_base::notifications::Coordinators;
use shoal_daemon_base::open_items::Following;
use shoal_hub::daemon::{
    Agents, AlertRecords, Approvals, Apps, Daemon, Dispatch, Files, GlobalConfig, Messages,
    OpenItemReads, Packages, QueueView, Receiver, Records, Registrations, RenumberedWorktree,
    Scopes, Settings, Signals, SpacePermissions, SpaceRecords, Spaces, Summaries, WorktreeRecords,
};

use shoal_ids::device_ids::DeviceId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::approvals::action::{ActionDecision, ActionProposal};
use shoal_protocol::hub::notices::HandBack;
use shoal_protocol::priority::Priority;
use shoal_protocol::{
    approvals::ApprovalRequest,
    config::permissions::Permissions,
    files::SentFile,
    hub::{
        directory::KeptRemoved,
        numbering::RepositoryNumbering,
        routing::ChainedMode,
        worktrees::{WorktreeNumbering, WorktreesReport},
    },
    model::{QueueEntry, Repository, Space},
    protocol::{AppMethod, Request},
    space_names::SpaceName,
};

use super::{Manager, approvals, scope::Caller, spaces, tree, workspace_files};
use shoal_protocol::files::Attacher;

pub(crate) use shoal_hub::{Elsewhere, Event, Incoming, Outgoing, Unanswered, numbering};

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn summaries(&self) -> &dyn Summaries {
        self
    }

    fn signals(&self) -> &dyn Signals {
        self
    }

    fn scopes(&self) -> &dyn Scopes {
        self
    }

    fn agents(&self) -> &dyn Agents {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn registrations(&self) -> &dyn Registrations {
        self
    }

    fn permissions(&self) -> &dyn SpacePermissions {
        self
    }

    fn messages(&self) -> &dyn Messages {
        self
    }

    fn files(&self) -> &dyn Files {
        self
    }

    fn approvals(&self) -> &dyn Approvals {
        self
    }

    fn queue_view(&self) -> &dyn QueueView {
        self
    }

    fn dispatch(&self) -> &dyn Dispatch {
        self
    }

    fn apps(self: Arc<Self>) -> Arc<dyn Apps> {
        self
    }

    fn open_items(self: Arc<Self>) -> Arc<dyn OpenItemReads> {
        self
    }

    fn packages(&self) -> &dyn Packages {
        self
    }

    fn global_config(&self) -> &dyn GlobalConfig {
        self
    }

    fn queue(&self) -> &dyn shoal_hub::daemon::Queue {
        self
    }

    fn cut_off_jobs(&self) -> &dyn shoal_hub::daemon::CutOffJobs {
        self
    }

    fn pooled_jobs(&self) -> &dyn shoal_hub::daemon::PooledJobs {
        self
    }

    fn coordinators(&self) -> &dyn Coordinators {
        self
    }

    fn devices(&self) -> &dyn shoal_hub::daemon::Devices {
        self
    }

    fn seeds(&self) -> &dyn shoal_hub::daemon::Seeds {
        self
    }

    fn own_records(&self) -> &dyn shoal_hub::daemon::OwnRecords {
        self
    }

    fn pooled_assignees(&self) -> &dyn shoal_hub::daemon::PooledAssignees {
        self
    }

    fn granted_assignees(&self) -> &dyn shoal_hub::daemon::GrantedAssignees {
        self
    }
}

impl Spaces for Manager {
    fn apply_change(
        &self,
        order: u64,
        opener: shoal_ids::space_ids::SpaceId,
        change: shoal_protocol::hub::notices::ThreadChange,
    ) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.spaces.apply_thread_change(self, order, opener, change))
    }

    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space_by_id(id))
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        Box::pin(self.spaces.find_space(id))
    }

    fn listed_spaces<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vec<Space>>> {
        Box::pin(self.spaces.listed_spaces(self, caller, Question::Control))
    }

    fn spaces_within<'a>(&'a self, root: Option<&'a SpaceId>) -> BoxFuture<'a, Result<Vec<Space>>> {
        Box::pin(self.spaces.spaces_within(self, root))
    }

    fn priority<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Priority>> {
        Box::pin(std::future::ready(Ok(self.spaces.space_priority(id))))
    }

    fn priority_set_on<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Priority>>> {
        Box::pin(std::future::ready(Ok(self.spaces.priority_set_on(id))))
    }

    fn receiver_from<'a>(
        &'a self,
        id: &'a SpaceId,
        past_acting: bool,
    ) -> BoxFuture<'a, Result<Receiver>> {
        Box::pin(async move {
            let (id, agents) = (id.clone(), self.spaces.tracked_agents(self).await);
            let (found, past_acting) = (self.store)
                .read(move |db| {
                    let nearest = tree::receiver_from(db, &id, &agents)?;
                    shoal_store::tree::past_acting(db, nearest, &agents, past_acting)
                })
                .await?;
            Ok(match found {
                tree::Receiver::Here(id) => Receiver::Here(id),
                tree::Receiver::Elsewhere(above) => {
                    Receiver::Elsewhere(shoal_protocol::hub::routing::Onward { above, past_acting })
                }
            })
        })
    }
}

impl Signals for Manager {
    fn watch_agents(&self) -> tokio::sync::watch::Receiver<u64> {
        self.signals.watch_agents()
    }

    fn watch_waiting_commands(&self) -> tokio::sync::watch::Receiver<u64> {
        self.agents.agent_queue().watch_waiting_commands()
    }
}

impl Scopes for Manager {
    fn reach<'a>(&'a self, caller: &'a Caller, need: Need) -> BoxFuture<'a, Result<Reach>> {
        Box::pin(self.coordination.reach(self, caller, need))
    }
}

impl Agents for Manager {
    fn attacher<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Attacher> {
        Box::pin(self.spaces.attacher(self, caller))
    }

    fn resume_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<Vec<String>>>> {
        use shoal_protocol::model::ResumeOutcome;
        Box::pin(async move {
            let space = shoal_protocol::space_names::SpaceSelector::id(id);
            let resume = shoal_protocol::model::AgentResume::default();
            let resumed = self
                .agents
                .resume_space(self, Caller::root(), &space, resume);
            Ok(match resumed.await? {
                ResumeOutcome::Queued { commands, .. } | ResumeOutcome::Commands { commands } => {
                    commands
                }
                ResumeOutcome::Continued { .. }
                | ResumeOutcome::Pooled
                | ResumeOutcome::Nothing { .. } => Vec::new(),
            })
        })
    }

    fn cancel_restores<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        let moving = &shoal_protocol::agent_ends::EndCause::Moving;
        Box::pin(self.agents.cancel_stopped_restores(self, id, moving))
    }

    fn set_launch_aside<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.set_launch_aside(self, id))
    }
}

impl Settings for Manager {
    fn repository_settings<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<crate::config::Effective>> {
        Box::pin(self.repositories.repository_settings_with_templates(id))
    }

    fn acts_on_global_config(&self) -> bool {
        Manager::acts_on_global_config(self)
    }
}

impl SpacePermissions for Manager {
    fn caller_permissions<'a>(
        &'a self,
        caller: &'a Caller,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Permissions>> {
        Box::pin(
            self.coordination
                .caller_permissions(self, caller, repository),
        )
    }

    fn chained_permissions<'a>(
        &'a self,
        chain: &'a [ChainedMode],
        repository: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Permissions>> {
        Box::pin(
            self.coordination
                .chained_permissions(self, chain, repository),
        )
    }

    fn chat_modes<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Vec<ChainedMode>>> {
        Box::pin(self.coordination.chat_modes(self, space))
    }

    fn space_permissions<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Permissions>> {
        Box::pin(self.coordination.space_permissions(self, id, repository))
    }
}

impl Messages for Manager {
    fn message<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.queue_agent_message(self, id, kind, message))
    }

    fn alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let queued = self.agents.alert_party(self, id, alert, for_user).await?;
            Ok(queued.is_some())
        })
    }
}

impl Files for Manager {
    fn kept_copies(&self, files: Vec<SentFile>) -> BoxFuture<'_, Result<Vec<SentFile>>> {
        Box::pin(self.spaces.kept_sent_files(files))
    }
}

impl Approvals for Manager {
    fn action_decision(&self, proposal: ActionProposal) -> BoxFuture<'_, Result<ActionDecision>> {
        Box::pin(self.coordination.action_decision(self, proposal))
    }

    fn pass_past_decider<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.coordination.pass_past_decider(self, request))
    }

    fn pass_past_removed_decider<'a>(
        &'a self,
        request: &'a ApprovalRequest,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.coordination.pass_past_removed_decider(self, request))
    }

    fn hand_back_refused(&self, refused: HandBack) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.coordination.hand_back_refused(self, refused))
    }
}

impl QueueView for Manager {
    fn visible_queue(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Box::pin(self.coordination.visible_queue(self))
    }
}

impl OpenItemReads for Manager {
    fn follow_open_items(self: Arc<Self>, origin: &str) -> Following {
        self.open_items.follow(origin, self.clone())
    }
}

impl Dispatch for Manager {
    fn answer(&self, request: Request) -> BoxFuture<'_, Result<Vec<serde_json::Value>>> {
        Box::pin(socket::answer(&self.paths.socket, request))
    }

    fn stream<'a>(
        &'a self,
        request: Request,
        out: &'a mut Outgoing,
        up: Option<Incoming>,
        started: Box<dyn FnOnce() + Send + 'a>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(socket::stream(
            &self.paths.socket,
            request,
            out,
            up,
            started,
        ))
    }
}

impl Apps for Manager {
    fn serve_app_request(
        self: Arc<Self>,
        method: AppMethod,
        device: Option<DeviceId>,
        data: Option<Vec<u8>>,
        out: Outgoing,
    ) -> Result<()> {
        Manager::serve_app_request(&self, method, device, data, out)
    }
}

impl Packages for Manager {
    fn package_state<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<String>> {
        Box::pin(self.spaces.package_state(self, space))
    }

    fn carried_preparations<'a>(
        &'a self,
        spaces: &'a [Space],
    ) -> BoxFuture<'a, Result<std::collections::HashSet<SpaceId>>> {
        Box::pin(self.spaces.carried_preparations(self, spaces))
    }

    fn write_package<'a>(
        &'a self,
        space: &'a Space,
        file: &'a std::path::Path,
    ) -> BoxFuture<'a, Result<crate::model::RemovedSpace>> {
        Box::pin(async move {
            let exported = self
                .spaces
                .write_kept_package(self, space, file.to_owned())
                .await?;
            Ok(exported.manifest.space.record)
        })
    }

    fn retire_space<'a>(
        &'a self,
        space: &'a Space,
        changed: bool,
    ) -> BoxFuture<'a, Result<shoal_protocol::hub::packages::Retirement>> {
        Box::pin(self.spaces.retire_space(self, space, changed))
    }

    fn discard_cut_off_pooled<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.discard_cut_off_pooled(self, id))
    }

    fn package_start<'a>(
        &'a self,
        space: &'a Space,
        packaged: &'a crate::model::RemovedSpace,
    ) -> BoxFuture<'a, Result<shoal_protocol::hub::packages::PackageStart>> {
        Box::pin(async move {
            Ok(shoal_protocol::hub::packages::PackageStart {
                request: self.spaces.package_start(self, space, packaged).await?,
                rank: self.carried_rank(&space.id).await?,
            })
        })
    }

    fn continue_handed_over<'a>(
        &'a self,
        id: &'a SpaceId,
        from: &'a str,
        continued: (shoal_protocol::hub::packages::Departure, bool),
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.continue_handed_over(self, id, from, continued))
    }
}

impl shoal_hub::daemon::CutOffJobs for Manager {
    fn rerun_cut_off<'a>(
        &'a self,
        job: &'a shoal_protocol::hub::reruns::CutOffJob,
    ) -> BoxFuture<'a, Result<shoal_protocol::hub::reruns::CutOffRerun>> {
        Box::pin(self.runner.rerun_cut_off(job))
    }

    fn report_rerun<'a>(
        &'a self,
        job: &'a shoal_protocol::hub::reruns::RerunJob,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.runner.report_rerun(self, job))
    }
}

impl shoal_hub::daemon::PooledJobs for Manager {
    fn runs_job<'a>(
        &'a self,
        origin: &'a shoal_protocol::repository::OriginKey,
        job: &'a crate::model::QueuedJob,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.runner.runs_pooled_job(self, origin, job))
    }

    fn queue_claimed_job<'a>(
        &'a self,
        task: &'a shoal_protocol::hub::pool::PooledTask,
    ) -> BoxFuture<'a, Result<shoal_ids::queue_entry_ids::QueueEntryId>> {
        Box::pin(self.runner.queue_claimed_job(self, task))
    }

    fn claimed_job<'a>(
        &'a self,
        space: &'a SpaceId,
    ) -> BoxFuture<'a, Result<shoal_hub::daemon::ClaimedJob>> {
        use shoal_hub::daemon::ClaimedJob;
        use shoal_runner::jobs::ClaimedHere;
        Box::pin(async move {
            Ok(match self.runner.claimed_job(space).await? {
                ClaimedHere::Waiting => ClaimedJob::Waiting,
                ClaimedHere::Held => ClaimedJob::Held,
                ClaimedHere::Started => ClaimedJob::Started,
                ClaimedHere::Gone => ClaimedJob::Gone,
            })
        })
    }

    fn waiting_job<'a>(
        &'a self,
        space: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<shoal_ids::queue_entry_ids::QueueEntryId>>> {
        Box::pin(self.runner.waiting_job(space))
    }

    fn drop_claimed_job<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.runner.drop_claimed_job(space))
    }
}

impl shoal_hub::daemon::Queue for Manager {
    fn queue_room(&self) -> BoxFuture<'_, Result<shoal_protocol::placement::snapshot::Capacity>> {
        Box::pin(self.agents.queue_room(self))
    }

    fn repository_demand(
        &self,
    ) -> BoxFuture<'_, Result<HashMap<RepositoryId, shoal_protocol::placement::snapshot::Demand>>>
    {
        Box::pin(self.agents.repository_demand(self))
    }

    fn pooled_start<'a>(
        &'a self,
        space: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<shoal_hub::daemon::PooledStart>>> {
        use shoal_agents::queue::placements::PooledStart as Here;
        use shoal_hub::daemon::PooledStart;
        Box::pin(async move {
            Ok(self
                .agents
                .pooled_start(space)
                .await?
                .map(|here| match here {
                    Here::Queued => PooledStart::Queued,
                    Here::Started => PooledStart::Started,
                    Here::Unqueued => PooledStart::Unqueued,
                }))
        })
    }

    fn wake_admission(&self) {
        self.agents.agent_queue().wake();
    }

    fn start_now<'a>(
        &'a self,
        entry: &'a shoal_ids::queue_entry_ids::QueueEntryId,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let started = self.agents.queue_start(self, entry.as_str(), false);
            started.await.map(drop)
        })
    }

    fn admit_now(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.agents.admit_now(self))
    }

    fn start_won<'a>(&'a self, space: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.agents.start_won(self, space))
    }
}

impl shoal_hub::daemon::OwnRecords for Manager {
    fn changes(
        &self,
    ) -> tokio::sync::broadcast::Receiver<Arc<shoal_protocol::subscriptions::changes::Changes>>
    {
        self.view.changes()
    }

    fn snapshot(&self) -> BoxFuture<'_, Result<shoal_hub::daemon::OwnSnapshot>> {
        Box::pin(async move {
            let current = self.view.current().await?;
            Ok(shoal_hub::daemon::OwnSnapshot {
                log: self.view.log().clone(),
                sequence: current.sequence,
                members: current.records.members().cloned().collect(),
            })
        })
    }
}

impl Registrations for Manager {
    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        Box::pin(std::future::ready(Ok(self.repositories.list())))
    }

    fn register_clone(&self, url: String, name: String) -> BoxFuture<'_, Result<Repository>> {
        Box::pin(self.repositories.register_clone(url, name))
    }

    fn read_origins(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.repositories.read_origins())
    }

    fn share_repository_as<'a>(
        &'a self,
        id: &'a RepositoryId,
        url: Option<String>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { self.repositories.share_as(id, url).await.map(drop) })
    }

    fn shared_repository_config_text<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(self.repositories.shared_repository_config_text(id))
    }

    fn take_repository_config_copy<'a>(
        &'a self,
        id: &'a RepositoryId,
        expected: Option<String>,
        text: Option<String>,
        keep: bool,
    ) -> BoxFuture<'a, Result<Option<std::path::PathBuf>>> {
        Box::pin((self.repositories).take_repository_config_copy(self, id, expected, text, keep))
    }

    fn take_repository_numbers(
        &self,
        numbers: Vec<RepositoryNumbering>,
    ) -> BoxFuture<'_, Result<()>> {
        let numbers = (numbers.into_iter())
            .map(|numbering| (numbering.repository, numbering.number))
            .collect();
        Box::pin(self.repositories.take_numbers(numbers))
    }
}

impl GlobalConfig for Manager {
    fn reload_config(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.reload_config_and_recheck())
    }
}

/// The spaces' records, as the hub reads and renumbers them in its own
/// connections and transactions.
pub(crate) struct HubRecords;

mod waiting;

impl Records for HubRecords {
    fn waiting(&self) -> &dyn shoal_hub::daemon::WaitingRecords {
        self
    }

    fn spaces(&self) -> &dyn SpaceRecords {
        self
    }

    fn worktrees(&self) -> &dyn WorktreeRecords {
        self
    }

    fn alerts(&self) -> &dyn AlertRecords {
        self
    }

    fn links(&self) -> &dyn shoal_hub::daemon::LinkRecords {
        self
    }
}

/// The spaces that come, go or change their number, which is all the holds
/// read of a space.
enum HeldSpaces {}

impl Route for HeldSpaces {
    type Source = SpaceKind;
    type Target = SpaceKind;

    fn affected(before: &State, after: &State, key: &Key) -> Vec<Key> {
        let number = |state: &State| state.get::<SpaceKind>(key).map(|space| space.number);
        (number(before) != number(after))
            .then(|| key.clone())
            .into_iter()
            .collect()
    }
}

impl SpaceRecords for HubRecords {
    fn parent_id(&self, state: &State, id: &SpaceId) -> Result<SpaceId> {
        shoal_store::parent_records::parent_id(state, id)
    }

    fn below_elsewhere(&self, db: &Read<'_>) -> Result<Vec<(SpaceId, SpaceId)>> {
        tree::below_elsewhere(db)
    }

    fn first_absent_above(&self, db: &Read<'_>, id: &SpaceId) -> Result<Option<SpaceId>> {
        Ok(tree::first_absent_above(db.state(), id))
    }

    fn reserved_numbers(&self, db: &Read<'_>) -> Result<Vec<SpaceNumber>> {
        let held = shoal_store::spaces::numbers_held(db.state());
        let requested: BTreeSet<SpaceNumber> =
            shoal_store::number_holds::held(db.state()).collect();
        Ok((requested.into_iter())
            .filter(|number| !held.contains(number))
            .collect())
    }

    fn kept_removed(&self, db: &Read<'_>) -> Result<KeptRemoved> {
        Ok(KeptRemoved {
            restored: Vec::new(),
            completed: shoal_store::removed_spaces::completed_ids(db.state())
                .into_iter()
                .filter(|id| shoal_spaces::removed_operations::settled(db.state(), id))
                .collect(),
            records: shoal_spaces::restore::kept_record_ids(db.state()),
            files: workspace_files::kept_ids(db.state()),
        })
    }

    fn hold_interests(&self) -> Vec<Interest> {
        use shoal_store::{number_holds, removed_spaces, space_files};
        vec![
            Interest::all::<HeldSpaces>(),
            Interest::all::<number_holds::NumberHoldKind>(),
            Interest::all::<removed_spaces::RemovedSpaceKind>(),
            Interest::all::<removed_spaces::CompletedRemovalKind>(),
            Interest::all::<shoal_spaces::removed_operations::RemovedOperations>(),
            Interest::all::<space_files::SpaceFileKind>(),
        ]
    }

    fn space_ids(&self, state: &State) -> HashSet<SpaceId> {
        shoal_store::spaces::ids(state).into_iter().collect()
    }

    fn space_number(
        &self,
        db: &Read<'_>,
        id: &SpaceId,
    ) -> Result<Option<(SpaceName, SpaceNumber)>> {
        let named = shoal_store::spaces::named(db.state(), id);
        Ok(named.and_then(|named| Some((named.name, named.number?))))
    }

    fn renumber_space(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        from: SpaceNumber,
        to: SpaceNumber,
    ) -> Result<()> {
        spaces::records::renumber(tx, id, to)?;
        approvals::renumber(tx, id, from, to)
    }

    fn renumber_reserved(
        &self,
        tx: &Write<'_>,
        from: SpaceNumber,
        to: SpaceNumber,
    ) -> Result<bool> {
        approvals::renumber_reserved(tx, from, to)
    }
}

impl WorktreeRecords for HubRecords {
    fn report(&self, state: &State) -> WorktreesReport {
        worktree_numbers::report(state)
    }

    fn interests(&self) -> Vec<Interest> {
        worktree_numbers::report_interests()
    }

    fn take_numbers(
        &self,
        tx: &Write<'_>,
        numbering: &WorktreeNumbering,
    ) -> Vec<RenumberedWorktree> {
        (worktree_numbers::take(tx, numbering).into_iter())
            .map(|renumbered| RenumberedWorktree {
                from: renumbered.from,
                to: renumbered.to,
                spaces: renumbered.spaces,
            })
            .collect()
    }

    fn forget_numbers(&self, tx: &Write<'_>) {
        worktree_numbers::forget_spares(tx);
    }
}

impl AlertRecords for HubRecords {
    fn renumber_alert(&self, tx: &Write<'_>, from: i64, to: i64) -> Result<bool> {
        if !shoal_daemon_base::alerts::numbering::renumber(tx, from, to) {
            return Ok(false);
        }
        shoal_coordination::threads::renumber_alert(tx, from, to)?;
        Ok(true)
    }
}

mod links;
pub(crate) mod notices;
mod seeds;
pub(crate) mod sending;
mod socket;
mod summaries;
#[cfg(test)]
mod tests;
