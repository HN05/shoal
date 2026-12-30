use shoal_daemon_base::Absent;

use super::{
    Recorded, agent_settings_records, agents, alert_records, assignees, claims, config_rejections,
    coordination, demos, hub, job_records, lease_records, leases, link_records, links, machines,
    merges, number_records, pool_records, queue, queue_records, relay, repository_records,
    review_records, reviews, runner, saved_records, saved_watch_records, seeds, stops, syncs,
    usage, wake_records,
};
use crate::daemon::*;

pub(crate) struct Supplied {
    pub(crate) notices: std::sync::Arc<std::sync::Mutex<Vec<shoal_protocol::hub::notices::Notice>>>,
    pub(crate) operations: Box<dyn Operations>,
    pub(crate) items: Box<dyn Items>,
    pub(crate) links: Box<dyn Links>,
    pub(crate) watches: Box<dyn Watches>,
    pub(crate) assignees: Box<dyn Assignees>,
    pub(crate) pull_requests: Box<dyn PullRequests>,
    pub(crate) merges: Box<dyn Merges>,
    pub(crate) agents: Box<dyn Agents>,
    pub(crate) callers: Box<dyn Callers>,
    pub(crate) queue: Box<dyn Queue>,
    pub(crate) executions: Box<dyn Executions>,
    pub(crate) stops: Box<dyn Stops>,
    pub(crate) places: Box<dyn Places>,
    pub(crate) messages: Box<dyn Messages>,
    pub(crate) repositories: Box<dyn Repositories>,
    pub(crate) syncs: Box<dyn Syncs>,
    pub(crate) seeds: Box<dyn Seeds>,
    pub(crate) settings: Box<dyn Settings>,
    pub(crate) config_rejections: Box<dyn ConfigRejections>,
    pub(crate) hub: Box<dyn Hub>,
    pub(crate) machines: Box<dyn Machines>,
    pub(crate) relay: Box<dyn Relay>,
    pub(crate) claims: Box<dyn Claims>,
    pub(crate) runner: Box<dyn Runner>,
    pub(crate) reviews: Box<dyn Reviews>,
    pub(crate) gate: Box<dyn Gate>,
    pub(crate) leases: Box<dyn Leases>,
    pub(crate) demos: Box<dyn Demos>,
    pub(crate) demo_records: Box<dyn DemoRecords>,
    pub(crate) usage: Box<dyn Usage>,
    pub(crate) link_records: Box<dyn LinkRecords>,
    pub(crate) turn_records: Box<dyn TurnRecords>,
    pub(crate) wake_records: Box<dyn WakeRecords>,
    pub(crate) saved_watch_records: Box<dyn SavedWatchRecords>,
    pub(crate) execution_records: Box<dyn ExecutionRecords>,
    pub(crate) queue_records: Box<dyn QueueRecords>,
    pub(crate) saved_records: Box<dyn SavedRecords>,
    pub(crate) agent_settings_records: Box<dyn AgentSettingsRecords>,
    pub(crate) alert_records: Box<dyn AlertRecords>,
    pub(crate) review_records: Box<dyn ReviewRecords>,
    pub(crate) repository_records: Box<dyn RepositoryRecords>,
    pub(crate) lease_records: Box<dyn LeaseRecords>,
    pub(crate) job_records: Box<dyn JobRecords>,
    pub(crate) number_records: Box<dyn NumberRecords>,
    pub(crate) pool_records: Box<dyn PoolRecords>,
    pub(crate) coordination: SuppliedToCoordination,
    pub(crate) recorded: Recorded,
}

pub(crate) struct SuppliedToCoordination {
    pub(crate) hub: Box<dyn shoal_coordination::daemon::Hub>,
    pub(crate) relay: Box<dyn shoal_coordination::daemon::Relay>,
    pub(crate) messages: Box<dyn shoal_coordination::daemon::Messages>,
    pub(crate) queue: Box<dyn shoal_coordination::daemon::Queue>,
    pub(crate) callers: Box<dyn shoal_coordination::daemon::Callers>,
    pub(crate) repositories: Box<dyn shoal_coordination::daemon::Repositories>,
    pub(crate) settings: Box<dyn shoal_coordination::daemon::Settings>,
    pub(crate) gate: Box<dyn shoal_coordination::daemon::Gate>,
    pub(crate) links: Box<dyn shoal_coordination::daemon::Links>,
    pub(crate) space_records: Box<dyn shoal_coordination::daemon::SpaceRecords>,
    pub(crate) review_records: Box<dyn shoal_coordination::daemon::ReviewRecords>,
    pub(crate) turn_records: Box<dyn shoal_coordination::daemon::TurnRecords>,
    pub(crate) alert_records: Box<dyn shoal_coordination::daemon::AlertRecords>,
    pub(crate) entities: Box<dyn shoal_coordination::daemon::Entities>,
}

impl Supplied {
    pub(super) fn recorded(recorded: &Recorded) -> Self {
        Self {
            notices: Default::default(),
            operations: Box::new(Absent),
            items: Box::new(recorded.clone()),
            links: Box::new(Absent),
            watches: Box::new(Absent),
            assignees: Box::new(Absent),
            pull_requests: Box::new(recorded.clone()),
            merges: Box::new(Absent),
            agents: Box::new(Absent),
            callers: Box::new(recorded.clone()),
            queue: Box::new(Absent),
            executions: Box::new(recorded.clone()),
            stops: Box::new(Absent),
            places: Box::new(recorded.clone()),
            messages: Box::new(recorded.clone()),
            repositories: Box::new(recorded.clone()),
            syncs: Box::new(Absent),
            seeds: Box::new(Absent),
            settings: Box::new(recorded.clone()),
            config_rejections: Box::new(Absent),
            hub: Box::new(Absent),
            machines: Box::new(Absent),
            relay: Box::new(Absent),
            claims: Box::new(Absent),
            runner: Box::new(Absent),
            reviews: Box::new(Absent),
            gate: Box::new(Absent),
            leases: Box::new(Absent),
            demos: Box::new(Absent),
            demo_records: Box::new(Absent),
            usage: Box::new(usage::Unrecorded),
            link_records: Box::new(Absent),
            turn_records: Box::new(recorded.clone()),
            wake_records: Box::new(Absent),
            saved_watch_records: Box::new(Absent),
            execution_records: Box::new(recorded.clone()),
            queue_records: Box::new(Absent),
            saved_records: Box::new(Absent),
            agent_settings_records: Box::new(Absent),
            alert_records: Box::new(Absent),
            review_records: Box::new(Absent),
            repository_records: Box::new(recorded.clone()),
            lease_records: Box::new(Absent),
            job_records: Box::new(Absent),
            number_records: Box::new(Absent),
            pool_records: Box::new(Absent),
            coordination: SuppliedToCoordination {
                hub: Box::new(Absent),
                relay: Box::new(Absent),
                messages: Box::new(recorded.clone()),
                queue: Box::new(super::coordination::queue::Empty),
                callers: Box::new(Absent),
                repositories: Box::new(recorded.clone()),
                settings: Box::new(recorded.clone()),
                gate: Box::new(Absent),
                links: Box::new(Absent),
                space_records: Box::new(recorded.clone()),
                review_records: Box::new(Absent),
                turn_records: Box::new(Absent),
                alert_records: Box::new(recorded.clone()),
                entities: Box::new(Absent),
            },
            recorded: recorded.clone(),
        }
    }

    pub(crate) fn alone(&mut self) {
        self.links = Box::new(links::NothingLinked::default());
        self.assignees = Box::new(assignees::Unassigned);
        self.merges = Box::new(merges::Unmerged);
        self.agents = Box::new(agents::Unsaved { queued: false });
        self.queue = Box::new(queue::Empty::default());
        self.stops = Box::new(stops::Stopped);
        self.syncs = Box::new(syncs::Unsynced);
        self.seeds = Box::new(seeds::Unseeded);
        self.config_rejections = Box::new(config_rejections::Unrejected);
        self.hub = Box::new(hub::Alone);
        self.machines = Box::new(machines::Alone);
        self.relay = Box::new(relay::Alone);
        self.claims = Box::new(claims::Granted);
        self.runner = Box::new(runner::Idle);
        self.reviews = Box::new(reviews::Unreviewed);
        self.leases = Box::new(leases::Unheld);
        self.demos = Box::new(demos::Unrun);
        self.demo_records = Box::new(demos::Unrun);
        self.link_records = Box::new(link_records::NothingLinked);
        self.lease_records = Box::new(lease_records::Unleased);
        self.job_records = Box::new(job_records::Unclaimed);
        self.wake_records = Box::new(wake_records::Unscheduled);
        self.saved_watch_records = Box::new(saved_watch_records::Unwatched);
        self.queue_records = Box::new(queue_records::Unqueued);
        self.saved_records = Box::new(saved_records::Unsaved(self.recorded.clone()));
        self.agent_settings_records = Box::new(agent_settings_records::Kept(self.recorded.clone()));
        self.alert_records = Box::new(alert_records::Unread);
        self.review_records = Box::new(review_records::Unreviewed);
        self.repository_records = Box::new(repository_records::Untouched(self.recorded.clone()));
        self.number_records = Box::new(number_records::Unnumbered);
        self.pool_records = Box::new(pool_records::Unclaimed);
        self.coordination.hub = Box::new(coordination::hub::Alone);
    }
}

impl NoticeRecords for Supplied {
    fn record_notice(
        &self,
        _tx: &shoal_store::Write<'_>,
        notice: shoal_protocol::hub::notices::Notice,
    ) -> anyhow::Result<crate::follow_ups::FollowUps> {
        self.notices.lock().unwrap().push(notice);
        Ok(Default::default())
    }

    fn notice_sequence(
        &self,
        _: &shoal_store::State,
        _: &shoal_ids::space_ids::SpaceId,
    ) -> shoal_protocol::hub::notices::NoticeSequence {
        Default::default()
    }

    fn continue_notice_sequence(
        &self,
        _: &shoal_store::Write<'_>,
        _: &shoal_ids::space_ids::SpaceId,
        _: shoal_protocol::hub::notices::NoticeSequence,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    fn take_carried_completion(
        &self,
        _: &shoal_store::Write<'_>,
        _: &shoal_ids::space_ids::SpaceId,
    ) -> Option<shoal_protocol::hub::notices::ThreadChange> {
        None
    }

    fn heard(
        &self,
        _: &shoal_store::State,
        _: &shoal_ids::space_ids::SpaceId,
    ) -> shoal_protocol::hub::notices::Heard {
        shoal_protocol::hub::notices::Heard {
            through: 0,
            state: shoal_protocol::hub::notices::PartyState::Working,
        }
    }

    fn keep_heard(
        &self,
        _: &shoal_store::Write<'_>,
        _: &shoal_ids::space_ids::SpaceId,
        _: std::collections::BTreeMap<
            shoal_ids::space_ids::SpaceId,
            shoal_protocol::hub::notices::Heard,
        >,
    ) {
    }

    fn take_carried(
        &self,
        _: &shoal_store::Write<'_>,
        _: &shoal_ids::space_ids::SpaceId,
    ) -> Option<
        std::collections::BTreeMap<
            shoal_ids::space_ids::SpaceId,
            shoal_protocol::hub::notices::CarriedParty,
        >,
    > {
        None
    }

    fn take_thread_change(
        &self,
        _: &shoal_store::Write<'_>,
        _: &shoal_ids::space_ids::SpaceId,
        _: u64,
        _: shoal_protocol::hub::notices::ThreadChange,
    ) -> anyhow::Result<bool> {
        unreachable!()
    }
}

impl Records for Supplied {
    fn notices(&self) -> &dyn NoticeRecords {
        self
    }

    fn for_view(self: std::sync::Arc<Self>) -> std::sync::Arc<dyn Records> {
        self
    }

    fn links(&self) -> &dyn LinkRecords {
        &*self.link_records
    }

    fn turns(&self) -> &dyn TurnRecords {
        &*self.turn_records
    }

    fn wakes(&self) -> &dyn WakeRecords {
        &*self.wake_records
    }

    fn saved_watches(&self) -> &dyn SavedWatchRecords {
        &*self.saved_watch_records
    }

    fn executions(&self) -> &dyn ExecutionRecords {
        &*self.execution_records
    }

    fn queue(&self) -> &dyn QueueRecords {
        &*self.queue_records
    }

    fn saved(&self) -> &dyn SavedRecords {
        &*self.saved_records
    }

    fn agent_settings(&self) -> &dyn AgentSettingsRecords {
        &*self.agent_settings_records
    }

    fn alerts(&self) -> &dyn AlertRecords {
        &*self.alert_records
    }

    fn reviews(&self) -> &dyn ReviewRecords {
        &*self.review_records
    }

    fn repositories(&self) -> &dyn RepositoryRecords {
        &*self.repository_records
    }

    fn leases(&self) -> &dyn LeaseRecords {
        &*self.lease_records
    }

    fn jobs(&self) -> &dyn JobRecords {
        &*self.job_records
    }

    fn numbers(&self) -> &dyn NumberRecords {
        &*self.number_records
    }

    fn pool(&self) -> &dyn PoolRecords {
        &*self.pool_records
    }

    fn demos(&self) -> &dyn DemoRecords {
        &*self.demo_records
    }

    fn coordination(&self) -> &dyn shoal_coordination::daemon::Records {
        self
    }
}

/// Keeps each event for the hub with the space notices, as a machine
/// joined to a network records it.
impl shoal_coordination::daemon::NoticeRecords for Supplied {
    fn record_event(
        &self,
        _: &shoal_store::Write<'_>,
        told: shoal_protocol::hub::routing::Told,
        fallback: shoal_protocol::hub::notices::Fallback,
    ) -> anyhow::Result<Option<shoal_daemon_base::signals::Wake>> {
        let event = shoal_protocol::hub::notices::Notice::Event { told, fallback };
        self.notices.lock().unwrap().push(event);
        Ok(Some(shoal_daemon_base::signals::Wake::HubOutbox))
    }
}

impl shoal_coordination::daemon::Records for Supplied {
    fn notices(&self) -> &dyn shoal_coordination::daemon::NoticeRecords {
        self
    }

    fn spaces(&self) -> &dyn shoal_coordination::daemon::SpaceRecords {
        &*self.coordination.space_records
    }

    fn reviews(&self) -> &dyn shoal_coordination::daemon::ReviewRecords {
        &*self.coordination.review_records
    }

    fn turns(&self) -> &dyn shoal_coordination::daemon::TurnRecords {
        &*self.coordination.turn_records
    }

    fn alerts(&self) -> &dyn shoal_coordination::daemon::AlertRecords {
        &*self.coordination.alert_records
    }
}
