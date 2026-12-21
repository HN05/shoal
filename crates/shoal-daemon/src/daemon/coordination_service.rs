//! What `shoal-coordination` needs of the rest of the daemon, which the
//! daemon implements here.
use shoal_daemon_base::callers::reach::Question;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_coordination::daemon::{
    Agents, AlertRecords, Attaching, Callers, Daemon, Entities, Files, Gate, Holds, Hub, Links,
    Merges, Messages, PassedUp, Queue, Records, Relay, Repositories, ReviewRecords, Settings,
    SpaceRecords, Spaces, TurnRecords,
};
use shoal_daemon_base::notifications::{Coordinators, Recorded, Source};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::member_ids::MemberId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::{AlertKind, MarkedAlert};
use shoal_protocol::approvals::action::{ActionDecision, ActionProposal};
use shoal_protocol::approvals::{ApprovalRequest, ProposalDecision};
use shoal_protocol::config::permissions::Permissions;
use shoal_protocol::files::{FileSource, NewFile, SentFile};
use shoal_protocol::hub::Member;
use shoal_protocol::hub::alerts::AlertMarks;
use shoal_protocol::hub::directory::HubView;
use shoal_protocol::hub::routing::ChainedMode;
use shoal_protocol::model::{Located, QueueEntry, Repository, RunningBuild, Space, Workspace};
use shoal_protocol::protocol::{Body, Operation};
use shoal_protocol::references::Mention;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Written;
use shoal_store::tree::{OwnAgents, TrackedAgents};
use shoal_store::{State, Write};

use crate::{
    config::{Config, Effective},
    daemon::{Manager, alerts::NewAlert, removing::Removing, scope::Caller},
    repository::Selector,
};

#[cfg(test)]
mod tests;

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn holds(&self) -> &dyn Holds {
        self
    }

    fn merges(&self) -> &dyn Merges {
        self
    }

    fn files(&self) -> &dyn Files {
        self
    }

    fn agents(&self) -> &dyn Agents {
        self
    }

    fn messages(&self) -> &dyn Messages {
        self
    }

    fn queue(&self) -> &dyn Queue {
        self
    }

    fn callers(&self) -> &dyn Callers {
        self
    }

    fn hub(&self) -> &dyn Hub {
        self
    }

    fn relay(&self) -> &dyn Relay {
        self
    }

    fn repositories(&self) -> &dyn Repositories {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn gate(&self) -> &dyn Gate {
        self
    }

    fn links(&self) -> &dyn Links {
        self
    }

    fn coordinators(&self) -> &dyn Coordinators {
        self
    }

    fn entities(&self) -> &dyn Entities {
        self
    }
}

impl Entities for Manager {
    fn mention<'a>(
        &'a self,
        caller: &'a Caller,
        directory: Option<&'a Path>,
        written: Written,
    ) -> BoxFuture<'a, Result<Mention>> {
        Box::pin(shoal_resolver::mention(self, caller, directory, written))
    }
}

impl Coordinators for Manager {
    fn tell<'a>(
        &'a self,
        alert: NewAlert,
        for_user: bool,
        source: Source,
    ) -> BoxFuture<'a, Result<shoal_daemon_base::alerts::Sent>> {
        Box::pin(
            self.coordination
                .send_up_alert(self, alert, for_user, source),
        )
    }
}

impl Spaces for Manager {
    fn space<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space(selector))
    }

    fn space_by_id<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Space>> {
        Box::pin(self.spaces.space_by_id(id))
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        Box::pin(self.spaces.find_space(id))
    }

    fn space_anywhere<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Located>> {
        Box::pin(self.spaces.space_anywhere(self, selector))
    }

    fn space_with_task_anywhere<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Located>> {
        Box::pin(self.spaces.space_with_task_anywhere(self, selector))
    }

    fn spaces_within<'a>(&'a self, root: Option<&'a SpaceId>) -> BoxFuture<'a, Result<Vec<Space>>> {
        Box::pin(self.spaces.spaces_within(self, root))
    }

    fn being_removed(&self, space: &Space) -> bool {
        self.spaces.being_removed(space)
    }

    fn workspace<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<Workspace>> {
        Box::pin(self.spaces.workspace(selector))
    }

    fn list_workspaces(&self) -> BoxFuture<'_, Result<Vec<Workspace>>> {
        Box::pin(self.spaces.list_workspaces())
    }

    fn read_spaces<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceId>>> {
        Box::pin(self.spaces.read_spaces(id))
    }

    fn worktree_accesses<'a>(
        &'a self,
        worktree: &'a shoal_ids::worktree_ids::WorktreeId,
    ) -> BoxFuture<'a, Result<Vec<shoal_daemon_base::callers::reach::worktrees::SpaceAccess>>> {
        Box::pin(std::future::ready(Ok(self
            .spaces
            .worktree_accesses(worktree))))
    }
}

impl Holds for Manager {
    fn user_holds<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(std::future::ready(Ok(self.spaces.user_holds(id))))
    }

    fn approval_guard<'a>(
        &'a self,
        request: &'a ApprovalRequest,
    ) -> BoxFuture<'a, Result<Box<dyn Send>>> {
        Box::pin(async move {
            let guard = self.spaces.hold_decision_guard(self, request).await?;
            Ok(Box::new(guard) as Box<dyn Send>)
        })
    }
}

impl Merges for Manager {
    fn ensure_current<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.spaces.ensure_merge_current(self, request))
    }
}

impl Files for Manager {
    fn attach_files<'a>(
        &'a self,
        space: &'a Space,
        source: FileSource,
        message: &'a str,
        files: Vec<NewFile>,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Attaching>> {
        Box::pin(async move {
            let (space, attacher) = (
                space.clone().into(),
                self.spaces.attacher(self, caller).await,
            );
            self.spaces
                .attach_files(self, &space, source, message, files, &attacher)
                .await
        })
    }

    fn sent_files(&self, paths: Vec<PathBuf>) -> BoxFuture<'_, Result<Vec<SentFile>>> {
        Box::pin(self.spaces.sent_files(paths))
    }

    fn queue_with_files<'a>(
        &'a self,
        space: Space,
        alert: NewAlert,
        attachments: Vec<NewFile>,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<i64>> {
        Box::pin(async move {
            let (id, text) = (space.id.clone(), alert.message.clone());
            let attacher = self.spaces.attacher(self, caller).await;
            self.spaces
                .queue_attached(self, space.into(), &text, attachments, |copies| {
                    let alert = NewAlert {
                        attachments: copies.iter().map(|copy| copy.path.clone()).collect(),
                        ..alert
                    };
                    let attacher = attacher.clone();
                    let record = Box::new(move |tx: &Write<'_>, id: &SpaceId| {
                        let source = FileSource::Message;
                        crate::daemon::workspace_files::record(tx, id, source, &attacher, &copies)
                    });
                    self.agents.queue_copied(self, &id, alert, record)
                })
                .await
        })
    }
}

impl Agents for Manager {
    fn tracked_agents(&self) -> BoxFuture<'_, TrackedAgents> {
        Box::pin(self.spaces.tracked_agents(self))
    }

    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>> {
        Box::pin(self.agents.own_agents())
    }
}

impl Messages for Manager {
    fn queue_alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<i64>> {
        Box::pin(self.agents.queue_alert(self, id, alert, for_user))
    }

    fn alert_party<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> BoxFuture<'a, Result<Option<i64>>> {
        Box::pin(self.agents.alert_party(self, id, alert, for_user))
    }

    fn mark_messages_delivered<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        alerts: Vec<MarkedAlert>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(
            self.agents
                .mark_agent_messages_delivered(self, selector, alerts),
        )
    }
}

impl Queue for Manager {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Box::pin(self.agents.queue_entries(self))
    }

    fn running_builds(&self) -> BoxFuture<'_, Result<Vec<RunningBuild>>> {
        Box::pin(self.agents.running_builds(self))
    }

    fn launch_parents(&self, entries: &[QueueEntry]) -> HashMap<QueueEntryId, SpaceId> {
        self.agents.launch_parents(entries)
    }

    fn started_launch<'a>(
        &'a self,
        entry: &'a QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Box::pin(self.agents.started_launch(entry))
    }
}

impl Callers for Manager {
    fn execution_caller<'a>(&'a self, token: &'a ScopeToken) -> BoxFuture<'a, Option<Caller>> {
        Box::pin(async move { self.agents.executions().scope(token).await })
    }
}

impl Hub for Manager {
    fn vouched_caller(&self, token: &ScopeToken) -> Option<Caller> {
        self.hub.vouched_caller(token)
    }

    fn runs_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(self.hub.runs_elsewhere(self, id))
    }

    fn ancestors_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(self.hub.ancestors_elsewhere(self, id))
    }

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(self.hub.reached_through_elsewhere(self, root))
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.hub.reaches_elsewhere(self, caller, id, question))
    }

    fn deciders_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        online: bool,
    ) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(self.hub.deciders_elsewhere(self, id, online))
    }

    fn deciders_from_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        online: bool,
    ) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(self.hub.deciders_from_elsewhere(self, id, online))
    }

    fn permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Box::pin(self.hub.permissions_elsewhere(self, id, repository))
    }

    fn space_permissions_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Option<Permissions>>> {
        Box::pin(self.hub.space_permissions_elsewhere(self, id, repository))
    }

    fn reported_above<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<(Option<Permissions>, Vec<ChainedMode>)>>> {
        Box::pin(self.hub.reported_above(self, id))
    }

    fn repositories_view(&self) -> BoxFuture<'_, Result<Option<HubView>>> {
        Box::pin(self.hub.repositories_view(self))
    }
}

impl Relay for Manager {
    fn action_decision_elsewhere(
        &self,
        proposal: ActionProposal,
    ) -> BoxFuture<'_, Result<ActionDecision>> {
        Box::pin(self.hub.action_decision_elsewhere(self, proposal))
    }

    fn message_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        kind: AlertKind,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.hub.message_elsewhere(self, id, kind, message))
    }

    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Box::pin(self.hub.ask_machine(self, machine, operation, caller))
    }

    fn ask_machine_or_hold<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Box::pin(
            self.hub
                .ask_machine_or_hold(self, machine, operation, caller),
        )
    }

    fn pass_up<'a>(&'a self, above: SpaceId, event: PassedUp<'a>) -> BoxFuture<'a, Result<()>> {
        let event = crate::daemon::hub_service::Event {
            name: event.name,
            space: event.space,
            kind: event.kind,
            for_user: event.for_user,
            message: event.message,
            agent: event.agent,
            files: event.files,
            wakes: event.wakes,
            delivery: shoal_ids::delivery_ids::DeliveryId::generate(),
        };
        Box::pin(self.hub.pass_up(self, above, event))
    }

    fn mark_alerts_elsewhere<'a>(
        &'a self,
        machine: &'a MemberId,
        marks: AlertMarks,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.hub.mark_alerts(self, machine, marks))
    }

    fn ask_member<'a>(
        &'a self,
        machine: &'a MemberId,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Box::pin(self.hub.ask_member(self, machine, operation, caller))
    }
}

impl Repositories for Manager {
    fn repository(&self, selector: Selector) -> BoxFuture<'_, Result<Repository>> {
        Box::pin(self.repositories.repository(selector))
    }

    fn repositories(&self) -> BoxFuture<'_, Result<Vec<Repository>>> {
        Box::pin(std::future::ready(Ok(self.repositories.list())))
    }
}

impl Settings for Manager {
    fn space_settings_in<'a>(
        &'a self,
        id: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(self.repositories.space_settings_in(id))
    }

    fn space_settings_from<'a>(
        &'a self,
        config: &'a Config,
        space: &'a Space,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(
            self.repositories
                .space_settings_from(self, config, space, repository),
        )
    }
}

impl Gate for Manager {
    fn give_gate<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.gate.give_gate(self, request))
    }
}

impl Links for Manager {
    fn ensure_not_pushing(&self, request: &ApprovalRequest) -> Result<()> {
        self.links.ensure_not_pushing(request)
    }

    fn decide_proposal<'a>(
        &'a self,
        request: ApprovalRequest,
        approve: bool,
        decision: ProposalDecision,
        env: Option<BTreeMap<String, String>>,
        routed_to: Option<&'a SpaceId>,
    ) -> BoxFuture<'a, Result<ApprovalRequest>> {
        Box::pin(
            self.links
                .decide_proposal(self, request, approve, decision, env, routed_to),
        )
    }

    fn prune_proposal_files<'a>(&'a self, request: &'a ApprovalRequest) -> BoxFuture<'a, ()> {
        Box::pin(self.links.prune_proposal_files(self, request))
    }
}

#[derive(Clone, Default)]
pub(crate) struct CoordinationRecords {
    pub(crate) removing: Removing,
    pub(crate) notices: super::hub_service::notices::NoticeWriter,
}

impl Records for CoordinationRecords {
    fn notices(&self) -> &dyn shoal_coordination::daemon::NoticeRecords {
        &self.notices
    }

    fn spaces(&self) -> &dyn SpaceRecords {
        self
    }

    fn reviews(&self) -> &dyn ReviewRecords {
        self
    }

    fn turns(&self) -> &dyn TurnRecords {
        self
    }

    fn alerts(&self) -> &dyn AlertRecords {
        self
    }
}

impl SpaceRecords for CoordinationRecords {
    fn require_taking_work(&self, db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<()> {
        self.removing.require_taking_work(db, id)
    }

    fn place_approved_hold(&self, tx: &Write<'_>, request: &ApprovalRequest) -> Result<()> {
        crate::daemon::holds::place_approved(tx, request, &self.removing)
    }
}

impl ReviewRecords for CoordinationRecords {
    fn joined_review(
        &self,
        tx: &Write<'_>,
        workspace: &SpaceId,
        writer: Option<&SpaceId>,
        starts: bool,
    ) -> Result<Option<shoal_protocol::reviews::ReviewId>> {
        let writer = shoal_reviews::written::Writer::of(writer);
        shoal_reviews::written::store::joined(tx, workspace, &writer, starts)
    }

    fn record_reviewer_agreement(
        &self,
        tx: &Write<'_>,
        review: shoal_protocol::reviews::ReviewId,
        thread: i64,
        by: &SpaceId,
    ) -> Result<()> {
        shoal_reviews::influences::record_reviewer_agreement(tx, review, thread, by)
    }
}

impl TurnRecords for CoordinationRecords {
    fn agent_turn(&self, state: &State, space: &SpaceId) -> (Option<i64>, Option<ExecutionId>) {
        crate::daemon::turn_state::turn_of(state, space)
    }
}

impl AlertRecords for CoordinationRecords {
    fn queue_alert_in(&self, tx: &Write<'_>, id: &SpaceId, alert: &NewAlert) -> Result<Recorded> {
        let queued = crate::daemon::messages::queue_in(
            tx,
            &crate::daemon::agent_service::AgentRecords,
            id,
            alert,
        )?;
        Ok(Recorded {
            id: queued.id,
            new: queued.new,
        })
    }
}
