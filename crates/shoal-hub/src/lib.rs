//! The hub role and membership of a hub. See `docs/design/hub.md`.
use std::sync::Arc;

use shoal_core::host_readings::HostReadings;
use shoal_core::{agents, config, process, refusal, repository};
use shoal_daemon_base::alerts::NewAlert;
use shoal_daemon_base::slow_record::SlowRecord;
use shoal_daemon_base::{
    claims::{Claim, ClaimKind, Claims, Wanted},
    config_state::ConfigState,
    gates::Gates,
    log,
    notifications::{About, Notifications},
};
use shoal_protocol::alerts::AlertKind;
use shoal_protocol::paths::Paths;
use shoal_protocol::time;
use shoal_store::Store;

#[cfg(debug_assertions)]
pub use compression::samples as link_samples;
pub use forwarding::{Elsewhere, Unanswered};
pub use machines::Named;
pub use migrations::SCHEMA;
pub use others::{OtherRecords, OtherSpace, OthersChange, SpaceCopy};
pub use owners::ClaimFailure;
pub use placement::Registration;
pub use pool::{
    bidding::OpenBid,
    claimed_space_unsettled,
    claims::{Step as ClaimStep, Work as ClaimedWork},
    claims_interest as pool_claims_interest, pool_claims,
};
pub use routing::files_stay_here;
pub use space_outlines::{OutlinedRepository, OutlinedWorktree, SpaceOutline, Unready};
pub use streams::{Answering, Incoming, Outgoing};
pub use telling::Event;

mod above_elsewhere;
mod accept;
mod alerts;
pub mod answers;
mod app_servers;

mod availability;
mod battery;
mod compression;
mod cut_off_jobs;
pub mod daemon;
mod device_links;
pub mod directory;
mod escalation;
mod follow_ups;
mod forwarding;
mod frames;
mod held_back;
pub mod identity;
mod installer;
mod kept_messages;
mod known_tree;
pub mod links;
pub mod listener;
mod machines;
mod machines_below;
mod member;
pub mod members;
pub mod membership;
mod messages;
mod migrations;
pub mod multiplex;
pub mod notices;
pub mod numbering;
mod open_items;
mod opened_elsewhere;
mod operations;
mod origins;
mod others;
mod outbox;
mod owners;
mod packages;
mod pairing;
mod pending_restores;
mod placement;
mod polls;
mod pool;
pub mod presence;
mod queue;

pub mod removal;
mod renaming;
mod replica;
mod reports;
mod restart_notices;
mod risk;
mod role;
mod rollouts;
pub mod routing;
pub mod sealing;
pub mod serving;
pub mod session;
mod sharing;
mod space_outlines;
#[cfg(test)]
mod specs;
#[cfg(test)]
mod stand_in;
pub mod streams;
mod telling;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod transport;
mod tree;
mod updating;
mod upstream_limits;
mod value_fetches;
mod values;
mod view;
mod worktree_homes;

use daemon::Daemon;
pub use removal::BelowElsewhere;

pub struct Hub {
    store: Store,
    gates: Arc<Gates>,
    slow_record: Arc<SlowRecord>,
    claims: Arc<Claims>,
    config: Arc<ConfigState>,
    notifications: Arc<Notifications>,
    paths: Paths,
    records: Arc<dyn daemon::Records>,
    http: shoal_http::Client,
    host: HostReadings,
    identity: tokio::sync::OnceCell<Arc<identity::Identity>>,
    codes: pairing::Codes,
    links: links::Links,
    name_revisions: std::sync::atomic::AtomicU64,
    refusal_alerts: accept::RefusalAlerts,
    listener: listener::Bound,
    member: member::Link,
    vouches: serving::Vouches,
    signals: Arc<shoal_daemon_base::signals::Signals>,
    deliveries: queue::Deliveries,
    packages: packages::Kept,
    handovers: packages::Handovers,
    dark: packages::DarkMachines,
    risk: risk::Risk,
    waiting: opened_elsewhere::Waiting,
    above_elsewhere: above_elsewhere::AboveElsewhere,
    reported_permissions:
        std::sync::Mutex<std::collections::HashMap<shoal_ids::space_ids::SpaceId, tree::Reported>>,
    reported: reports::Reported,
    shared_files: sharing::config::Files,
    shared_repositories: sharing::repositories::Repositories,
    shared_repository_configs: sharing::repository_configs::RepositoryConfigs,
    capacities: placement::Capacities,
    remeasure: tokio::sync::Notify,
    placers: placement::Placers,
    cut_off_jobs: tokio::sync::Notify,
    /// A move ended with the hub's own spaces still there.
    own_moves_kept: tokio::sync::Notify,
    alert_changes: alerts::copies::Changes,
    shared_polls: Arc<shoal_daemon_base::shared_polls::SharedPolls>,
    poll_relay: polls::relay::Relay,
    shared_limits: Arc<shoal_daemon_base::shared_limits::SharedLimits>,
    limit_relay: upstream_limits::relay::Relay,
    /// Holding this machine's claims before it goes dark excludes a look at
    /// the pool, so the look lets no held launch go meanwhile.
    pool_turn: tokio::sync::Mutex<()>,
    pool_revision_heard: std::sync::Mutex<Option<shoal_protocol::hub::pool::HeardRevision>>,
    offered: pool::offers::Offered,
    imports: pool::imports::Imports,
    pool_changes: pool::offers::Changes,
    bids: pool::bids::Bids,
    holds: pool::holds::Holds,
    late_wins: pool::holds::LateWins,
    rollouts: rollouts::Rollouts,
    runner_labels: pool::RunnerLabels,
    view_batches: tokio::sync::watch::Sender<replica::view_batches::ViewBatches>,
    replica_changes: tokio::sync::watch::Sender<()>,
    pushers: replica::pushers::Pushers,
    others: others::Offered,
}

impl Hub {
    #[expect(
        clippy::too_many_arguments,
        reason = "what the hub shares with the daemon's other subsystems"
    )]
    pub fn new(
        store: Store,
        signals: Arc<shoal_daemon_base::signals::Signals>,
        gates: Arc<Gates>,
        slow_record: Arc<SlowRecord>,
        claims: Arc<Claims>,
        config: Arc<ConfigState>,
        notifications: Arc<Notifications>,
        paths: Paths,
        records: Arc<dyn daemon::Records>,
        http: shoal_http::Client,
        shared_polls: Arc<shoal_daemon_base::shared_polls::SharedPolls>,
        shared_limits: Arc<shoal_daemon_base::shared_limits::SharedLimits>,
        host: HostReadings,
    ) -> Self {
        Self {
            store,
            gates,
            slow_record,
            claims,
            config,
            notifications,
            paths,
            records,
            http,
            host,
            identity: Default::default(),
            codes: Default::default(),
            links: Default::default(),
            name_revisions: Default::default(),
            refusal_alerts: Default::default(),
            listener: Default::default(),
            member: Default::default(),
            vouches: Default::default(),
            signals,
            deliveries: Default::default(),
            packages: Default::default(),
            handovers: Default::default(),
            dark: Default::default(),
            risk: Default::default(),
            waiting: Default::default(),
            above_elsewhere: Default::default(),
            reported_permissions: Default::default(),
            reported: Default::default(),
            shared_files: Default::default(),
            shared_repositories: Default::default(),
            shared_repository_configs: Default::default(),
            capacities: Default::default(),
            remeasure: Default::default(),
            placers: Default::default(),
            cut_off_jobs: Default::default(),
            own_moves_kept: Default::default(),
            alert_changes: Default::default(),
            shared_polls,
            poll_relay: Default::default(),
            shared_limits,
            limit_relay: Default::default(),
            pool_turn: Default::default(),
            pool_revision_heard: Default::default(),
            offered: Default::default(),
            imports: Default::default(),
            pool_changes: Default::default(),
            bids: Default::default(),
            holds: Default::default(),
            late_wins: Default::default(),
            rollouts: Default::default(),
            runner_labels: Default::default(),
            view_batches: Default::default(),
            replica_changes: Default::default(),
            pushers: Default::default(),
            others: Default::default(),
        }
    }
}

impl Hub {
    async fn claim(&self, kind: ClaimKind, subject: &str) -> anyhow::Result<Claim> {
        (self.claims).take(Wanted::exclusive(kind, [subject])).await
    }

    async fn notify(&self, daemon: &dyn Daemon, about: About, kind: AlertKind, message: String) {
        let alert = NewAlert::shoal(kind, about, message);
        self.notifications
            .notify(daemon.coordinators(), alert)
            .await;
    }

    /// Tell this machine's owner and agents `message`, and the owner alone
    /// the `step` it takes.
    async fn tell_machine(
        &self,
        daemon: &dyn Daemon,
        kind: AlertKind,
        message: String,
        step: impl Into<String>,
    ) {
        let alert = NewAlert::shoal(kind, About::default(), message).for_owner(step);
        self.notifications
            .notify(daemon.coordinators(), alert)
            .await;
    }
}

pub async fn run(hub: Arc<Hub>, daemon: Arc<dyn Daemon>, restarts_on_update: bool) {
    hub.member.restarts_on_update(restarts_on_update);
    hub.connect_values(&daemon);
    tokio::join!(
        listener::run(hub.clone(), daemon.clone()),
        hub.report_own_spaces(&*daemon),
        hub.expire_held(&*daemon),
        hub.keep_sending_outbox(&*daemon),
        hub.keep_delivering_here(&*daemon),
        hub.keep_following_spaces(&*daemon),
        hub.escalate_waiting(&*daemon),
        hub.keep_marking_presence(&*daemon),
        hub.keep_alerting_drops(&*daemon),
        hub.keep_taking_over_dark_machines(&daemon),
        hub.keep_rerunning_cut_off_jobs(&*daemon),
        hub.keep_sharing_own(&daemon),
        hub.keep_own_alert_copies(&*daemon),
        hub.keep_replica(&*daemon),
        hub.keep_other_records(&*daemon),
        hub.keep_view_batches(&*daemon),
        hub.keep_own_polls(&*daemon),
        hub.keep_own_limits(&*daemon),
        hub.keep_continuing(&daemon),
        hub.keep_retiring_after_own_moves(&*daemon),
        hub.keep_tending_pool(&daemon),
        hub.keep_bidding(&daemon),
        hub.keep_rolling_out(&daemon),
        hub.keep_staging(&*daemon),
        hub.keep_switching(&*daemon),
        member::run(hub.clone(), daemon.clone()),
    );
}

pub async fn accept_socket_link(
    hub: Arc<Hub>,
    daemon: Arc<dyn Daemon>,
    stream: tokio::net::UnixStream,
    protocol: u32,
    hello: serde_json::Value,
) {
    let (reader, writer) = stream.into_split();
    let channel = transport::Channel::stream(tokio::io::BufReader::new(reader), writer);
    (hub.accept_member(&daemon, channel, protocol, hello, accept::Over::Socket)).await;
}

pub const MAX_SHOWN_TEXT_BYTES: usize = 300;

/// `text` may quote what the other side of a link sent before it was
/// authenticated.
pub fn shown(text: &str) -> String {
    let printable: String = (text.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    shoal_text::cut_bytes(printable, MAX_SHOWN_TEXT_BYTES)
}

#[cfg(test)]
mod tests;
