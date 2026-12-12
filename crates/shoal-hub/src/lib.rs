//! The hub role and membership of a hub. See `docs/design/hub.md`.
use std::sync::Arc;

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
pub use owners::ClaimFailure;
pub use placement::Registration;
pub use pool::{
    claimed_space_unsettled,
    claims::{Step as ClaimStep, Work as ClaimedWork},
    pool_claims,
};
pub use routing::files_stay_here;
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
mod member;
pub mod members;
pub mod membership;
mod messages;
mod migrations;
pub mod multiplex;
pub mod numbering;
mod open_items;
mod opened_elsewhere;
mod operations;
mod owners;
mod packages;
mod pairing;
mod placement;
mod polls;
mod pool;
pub mod presence;
mod queue;

pub mod removal;
mod renaming;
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

use daemon::Daemon;
pub use removal::BelowElsewhere;

/// The hub role and membership of this machine, with the daemon's services
/// they use.
pub struct Hub {
    store: Store,
    gates: Arc<Gates>,
    /// The slow units of work the daemon keeps, which this service's
    /// units join.
    slow_record: Arc<SlowRecord>,
    claims: Arc<Claims>,
    config: Arc<ConfigState>,
    notifications: Arc<Notifications>,
    paths: Paths,
    records: Arc<dyn daemon::Records>,
    /// The daemon's HTTP client, which downloads the releases the hub
    /// installs.
    http: shoal_http::Client,
    identity: tokio::sync::OnceCell<Arc<identity::Identity>>,
    /// As the hub: the pairing codes it issued.
    codes: pairing::Codes,
    /// As the hub: its members' open links.
    links: links::Links,
    /// As the hub: the revision of the last name it told a machine.
    name_revisions: std::sync::atomic::AtomicU64,
    /// As the hub: when it last alerted the user to each refused member.
    refusal_alerts: accept::RefusalAlerts,
    /// As the hub: where its listener is bound, or why it is not.
    listener: listener::Bound,
    /// As a member: its link to the hub.
    member: member::Link,
    /// The callers other machines vouch for, while this machine answers
    /// their forwarded requests.
    vouches: serving::Vouches,
    /// As a member: wakes the sending of what its outbox keeps.
    outbox: tokio::sync::Notify,
    /// As the hub: who delivers what it holds for each machine now.
    deliveries: queue::Deliveries,
    /// As the hub: the packages of intermittent machines' spaces it keeps.
    packages: packages::Kept,
    /// As the hub: what wakes the work that waits on its hand-overs.
    handovers: packages::Handovers,
    /// As the hub: what it tried to take over from the machines that went
    /// dark.
    dark: packages::DarkMachines,
    /// As a member: what may take this machine dark soon.
    risk: risk::Risk,
    /// As a member: the threads spaces opened on other machines that wait,
    /// as last read.
    waiting: opened_elsewhere::Waiting,
    /// As a member: the spaces with a space below them on another machine,
    /// as last read.
    above_elsewhere: above_elsewhere::AboveElsewhere,
    /// The effective permissions the hub last listed of each space on
    /// another machine that this machine read, which stand while it cannot
    /// be asked.
    reported_permissions:
        std::sync::Mutex<std::collections::HashMap<shoal_ids::space_ids::SpaceId, tree::Reported>>,
    /// The spaces of this machine the hub took in its last report.
    reported: reports::Reported,
    /// This machine's side of the shared config.
    shared_files: sharing::config::Files,
    /// This machine's side of the shared repositories.
    shared_repositories: sharing::repositories::Repositories,
    /// This machine's side of the shared repositories' local configs.
    shared_local_configs: sharing::local_configs::LocalConfigs,
    /// As the hub: the capacity each machine last reported.
    capacities: placement::Capacities,
    /// Wakes the measuring of this machine's capacity before its time.
    remeasure: tokio::sync::Notify,
    /// As the hub: the app registered as the placer.
    placers: placement::Placers,
    /// As the hub: wakes the reruns of the CI jobs machines cut off.
    cut_off_jobs: tokio::sync::Notify,
    /// As the hub: the changes to its copies of the machines' alerts to
    /// the user.
    alert_changes: alerts::copies::Changes,
    /// This machine's side of the polls the hub's machines share.
    shared_polls: Arc<shoal_daemon_base::shared_polls::SharedPolls>,
    /// As the hub: what each machine announced of the shared polls, and
    /// the latest reads.
    poll_relay: polls::relay::Relay,
    /// This machine's side of the upstream limits the hub's machines share.
    shared_limits: Arc<shoal_daemon_base::shared_limits::SharedLimits>,
    /// As the hub: each machine's last report of its upstream limits.
    limit_relay: upstream_limits::relay::Relay,
    /// Keeps a look at the pool apart from holding this machine's claims
    /// before it goes dark, so the look lets no held launch go meanwhile.
    pool_turn: tokio::sync::Mutex<()>,
    /// The pool's latest revision this machine heard in a reply to its job
    /// reports.
    pool_revision_heard: std::sync::Mutex<Option<shoal_protocol::hub::pool::HeardRevision>>,
    /// As a member: the pooled tasks the hub last offered this machine.
    offered: pool::offers::Offered,
    /// As the hub: the changes to its pool, which its machines follow.
    pool_changes: pool::offers::Changes,
    /// As the hub: the bids that wait for its pooled tasks.
    bids: pool::bids::Bids,
    maybe_kept: pool::maybe_kept::MaybeKept,
    /// As the hub: the steps its rollout's decisions left to run.
    rollouts: rollouts::Rollouts,
    /// As the hub: the labels each machine's runner polls for.
    runner_labels: pool::RunnerLabels,
}

impl Hub {
    #[expect(
        clippy::too_many_arguments,
        reason = "what the hub shares with the daemon's other subsystems"
    )]
    pub fn new(
        store: Store,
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
            identity: Default::default(),
            codes: Default::default(),
            links: Default::default(),
            name_revisions: Default::default(),
            refusal_alerts: Default::default(),
            listener: Default::default(),
            member: Default::default(),
            vouches: Default::default(),
            outbox: Default::default(),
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
            shared_local_configs: Default::default(),
            capacities: Default::default(),
            remeasure: Default::default(),
            placers: Default::default(),
            cut_off_jobs: Default::default(),
            alert_changes: Default::default(),
            shared_polls,
            poll_relay: Default::default(),
            shared_limits,
            limit_relay: Default::default(),
            pool_turn: Default::default(),
            pool_revision_heard: Default::default(),
            offered: Default::default(),
            pool_changes: Default::default(),
            bids: Default::default(),
            maybe_kept: Default::default(),
            rollouts: Default::default(),
            runner_labels: Default::default(),
        }
    }
}

impl Hub {
    /// Claim `subject` of `kind`, once no other claim holds it.
    async fn claim(&self, kind: ClaimKind, subject: &str) -> anyhow::Result<Claim> {
        (self.claims).take(Wanted::exclusive(kind, [subject])).await
    }

    /// Tell the user `message`, of `kind`, about what `about` names, or
    /// its coordinator.
    async fn notify(&self, daemon: &dyn Daemon, about: About, kind: AlertKind, message: String) {
        let alert = NewAlert::shoal(kind, about, message);
        self.notifications
            .notify(daemon.coordinators(), alert)
            .await;
    }
}

/// Run the hub's work until the daemon stops. While this daemon is the hub,
/// it serves the listener and keeps its own machine's spaces and shared
/// files in its directory. While it is a member, it keeps its link to the
/// hub. `restarts_on_update` decides what following the hub's version tells
/// the user.
pub async fn run(hub: Arc<Hub>, daemon: Arc<dyn Daemon>, restarts_on_update: bool) {
    hub.member.restarts_on_update(restarts_on_update);
    hub.connect_values(&daemon);
    tokio::join!(
        listener::run(hub.clone(), daemon.clone()),
        hub.report_own_spaces(&*daemon),
        hub.expire_held(&*daemon),
        hub.escalate_waiting(&*daemon),
        hub.keep_marking_presence(&*daemon),
        hub.keep_alerting_drops(&*daemon),
        hub.keep_taking_over_dark_machines(&daemon),
        hub.keep_rerunning_cut_off_jobs(&*daemon),
        hub.keep_sharing_own(&daemon),
        hub.keep_own_alert_copies(&*daemon),
        hub.keep_own_polls(&*daemon),
        hub.keep_own_limits(&*daemon),
        hub.keep_continuing(&daemon),
        hub.keep_tending_pool(&daemon),
        hub.keep_rolling_out(&daemon),
        hub.keep_staging(&*daemon),
        hub.keep_switching(&*daemon),
        member::run(hub.clone(), daemon.clone()),
    );
}

/// Serve the link a member opened on the daemon's socket with `hello`, in a
/// request of `protocol`, until it ends.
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

/// The most of what the other side of a link sent that the daemon keeps or
/// shows.
pub const SHOWN_TEXT: usize = 300;

/// `text`, which may quote what the other side of a link sent before it was
/// authenticated, as the daemon keeps and shows it: one line of printable
/// text, at most [`SHOWN_TEXT`] bytes.
pub fn shown(text: &str) -> String {
    let printable: String = (text.chars())
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    shoal_text::cut_bytes(printable, SHOWN_TEXT)
}

#[cfg(test)]
mod tests;
