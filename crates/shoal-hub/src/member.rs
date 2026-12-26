use shoal_daemon_base::notifications::About;
use shoal_protocol::alerts::AlertKind;
use shoal_retry::Delays;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use backon::ExponentialBuilder;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{
    HubRole, Membership, Route,
    availability::{Availability, Classified},
    link::{Call, Intent, RefusalReason, Reply},
};
use tokio::sync::Notify;

use super::{
    identity::Identity,
    membership::{self, Joined, LinkNumber},
    session::{self, Calls, End, Side},
    shown,
};
use crate::{
    Hub,
    daemon::Daemon,
    log,
    refusal::{Reason, Refusal as Refused},
};

mod connect;
mod follow;
mod join;
mod open;
pub(crate) mod stage;
mod switch;

pub(crate) use follow::reads_state;

use connect::Transport;
use open::{Expected, LinkRefused, Opened, Plan, Welcomed};

const RECONNECT_CAP: Duration = Duration::from_secs(5 * 60);

/// The waits are spread, so the
/// members a restarted hub dropped do not all come back at once.
fn reconnects() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(RECONNECT_CAP)
        .with_jitter()
}

pub(crate) const LONGEST_RECONNECT: Duration = RECONNECT_CAP.saturating_mul(2);

#[derive(Default)]
pub(super) struct Link {
    state: tokio::sync::watch::Sender<State>,
    wake: Notify,
    unsealed_alert: UnsealedAlert,
    availability: Mutex<Option<Classified>>,
    availability_changes: std::sync::atomic::AtomicU64,
    followed: follow::Followed,
    restarts_on_update: std::sync::atomic::AtomicBool,
    links: std::sync::atomic::AtomicI64,
    asleep: std::sync::atomic::AtomicBool,
    staging: Notify,
    switch: Mutex<Option<switch::Switch>>,
    switching: Notify,
}

/// Anyone between this machine and the hub could have sent an unsealed
/// refusal.
const UNSEALED_ALERT_EVERY: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
struct UnsealedAlert(Mutex<Option<tokio::time::Instant>>);

impl UnsealedAlert {
    fn due(&self) -> bool {
        let now = tokio::time::Instant::now();
        let mut last = self.0.lock().unwrap();
        let due = last.is_none_or(|alerted| now.duration_since(alerted) >= UNSEALED_ALERT_EVERY);
        if due {
            *last = Some(now);
        }
        due
    }
}

#[derive(Default)]
struct State {
    open: Option<Open>,
    problem: Option<String>,
    refused_for: Option<crate::updating::HubRelease>,
    attempting: bool,
    stage: Option<stage::Notice>,
}

impl State {
    fn opening(&self) -> bool {
        self.attempting && self.open.is_none() && self.problem.is_none()
    }
}

struct Open {
    calls: Arc<Calls>,
    link: LinkNumber,
    member: MemberId,
}

impl Link {
    pub(super) fn restarts_on_update(&self, restarts: bool) {
        (self.restarts_on_update).store(restarts, std::sync::atomic::Ordering::Relaxed);
    }

    pub(super) fn restarts(&self) -> bool {
        (self.restarts_on_update).load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(super) fn sleeps(&self, asleep: bool) {
        (self.asleep).store(asleep, std::sync::atomic::Ordering::Relaxed);
    }

    pub(super) fn reread(&self) {
        self.wake.notify_one();
    }

    fn asleep(&self) -> bool {
        self.asleep.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(super) fn calls(&self) -> Option<Arc<Calls>> {
        let state = self.state.borrow();
        state.open.as_ref().map(|open| open.calls.clone())
    }

    pub(crate) async fn link_ends(&self, calls: &Arc<Calls>) {
        let mut state = self.state.subscribe();
        let open = |state: &State| {
            (state.open.as_ref()).is_some_and(|open| Arc::ptr_eq(&open.calls, calls))
        };
        // A sender that went ends every link with it.
        let _ = state.wait_for(|state| !open(state)).await;
    }

    pub(super) fn calls_as(&self, member: &MemberId) -> Option<Arc<Calls>> {
        let state = self.state.borrow();
        let open = state.open.as_ref().filter(|open| &open.member == member)?;
        Some(open.calls.clone())
    }

    /// The link this machine opens as `member`, once one is open.
    pub(crate) async fn linked_as(&self, member: &MemberId) -> Arc<Calls> {
        let mut state = self.state.subscribe();
        loop {
            if let Some(calls) = self.calls_as(member) {
                return calls;
            }
            // The sender lives as long as the link, which the waiter borrows.
            let _ = state.changed().await;
        }
    }

    pub(super) fn link_of(&self, calls: &Arc<Calls>) -> Option<LinkNumber> {
        let state = self.state.borrow();
        let open = state.open.as_ref()?;
        Arc::ptr_eq(&open.calls, calls).then_some(open.link)
    }

    pub(super) fn next_link(&self) -> LinkNumber {
        let opened = (self.links).fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        LinkNumber(opened + 1)
    }

    pub(super) fn has_availability(&self, availability: Availability) -> bool {
        let told = *self.availability.lock().unwrap();
        told.is_some_and(|told| told.availability == availability)
    }

    pub(super) fn told(&self, availability: Classified) {
        let before = self.availability.lock().unwrap().replace(availability);
        if before.map(|before| before.availability) != Some(availability.availability) {
            (self.availability_changes).fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    pub(super) fn availability_changes(&self) -> u64 {
        (self.availability_changes).load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(super) fn serve(&self, calls: Arc<Calls>, link: LinkNumber, member: MemberId) {
        self.followed.welcomed();
        let open = Open {
            calls,
            link,
            member,
        };
        self.state.send_replace(State {
            open: Some(open),
            problem: None,
            refused_for: None,
            attempting: false,
            stage: None,
        });
    }

    pub(super) fn down(&self, problem: Option<String>) {
        let problem = problem.as_deref().map(shown);
        self.state.send_replace(State {
            open: None,
            problem,
            refused_for: None,
            attempting: false,
            stage: None,
        });
    }

    pub(crate) fn refused_for_release(&self) -> Option<crate::updating::HubRelease> {
        self.state.borrow().refused_for.clone()
    }

    fn refused_for(&self, problem: &str, release: crate::updating::HubRelease) {
        self.state.send_replace(State {
            open: None,
            problem: Some(shown(problem)),
            refused_for: Some(release),
            attempting: false,
            stage: None,
        });
    }

    pub(crate) fn stage_notice(&self) -> Option<stage::Notice> {
        self.state.borrow().stage.clone()
    }

    fn noticed(&self, notice: stage::Notice) {
        self.state.send_modify(|state| state.stage = Some(notice));
        self.staging.notify_one();
    }

    fn unnoticed(&self, version: &str) -> bool {
        self.state.send_if_modified(|state| {
            let held = (state.stage.as_ref()).is_some_and(|notice| notice.version == version);
            if held {
                state.stage = None;
            }
            held
        })
    }

    fn staging_wake(&self) -> &Notify {
        &self.staging
    }

    fn switches_from(&self, version: &str) -> Option<stage::Notice> {
        let mut taken = None;
        self.state.send_if_modified(|state| {
            taken = state.stage.take_if(|notice| notice.version == version);
            taken.is_some()
        });
        taken
    }

    fn switch(&self, switch: switch::Switch) {
        *self.switch.lock().unwrap() = Some(switch);
        self.switching.notify_one();
    }

    fn take_switch(&self) -> Option<switch::Switch> {
        self.switch.lock().unwrap().take()
    }

    fn attempt(&self) {
        self.state.send_modify(|state| state.attempting = true);
    }

    pub(super) async fn opened_or_failed(&self) {
        let mut state = self.state.subscribe();
        // The sender lives as long as the link, which the waiter borrows.
        let _ = state.wait_for(|state| !state.opening()).await;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Attempt {
    Idle(Option<String>),
    Connect { joined: Box<Joined>, route: Route },
}

pub(super) async fn run(hub: Arc<Hub>, daemon: Arc<dyn Daemon>) {
    let mut reloaded = hub.config.watch();
    let mut delays = Delays::new(reconnects());
    loop {
        hub.member.attempt();
        let attempt = hub.link_attempt(&*daemon).await;
        let retry = match attempt {
            Ok(Attempt::Idle(problem)) => {
                hub.member.down(problem);
                false
            }
            Ok(attempt) => match hub.keep_link(&daemon, attempt).await {
                Kept::Served => {
                    delays.reset();
                    true
                }
                Kept::Failed => true,
                // What the link reads changed, and the notice that said so
                // is spent: read it again at once.
                Kept::Stopped => {
                    hub.member.down(None);
                    continue;
                }
            },
            Err(error) => {
                log!("hub: {error:#}");
                hub.member.down(Some(format!("{error:#}")));
                true
            }
        };
        if retry {
            tokio::select! {
                () = tokio::time::sleep(delays.take()) => continue,
                _ = reloaded.changed() => {}
                () = hub.member.wake.notified() => {}
            }
        } else {
            tokio::select! {
                _ = reloaded.changed() => {}
                () = hub.member.wake.notified() => {}
            }
        }
        delays.reset();
        reloaded.borrow_and_update();
    }
}

struct HubRefusal<'a> {
    refused: LinkRefused,
    member: Option<&'a MemberId>,
}

fn plan_member(attempt: &Attempt) -> Option<&MemberId> {
    match attempt {
        Attempt::Connect { joined, .. } => Some(&joined.membership.member),
        Attempt::Idle(_) => None,
    }
}

struct WelcomedLink {
    transport: Transport,
    link: LinkNumber,
    member: MemberId,
}

enum Kept {
    Served,
    Failed,
    Stopped,
}

impl Hub {
    async fn link_attempt(&self, daemon: &dyn Daemon) -> Result<Attempt> {
        let Some(settings) = self.hub_settings(daemon).filter(|hub| !hub.enabled) else {
            return Ok(Attempt::Idle(None));
        };
        let Some(joined) = membership::load(&self.store.state()) else {
            return Ok(Attempt::Idle(None));
        };
        if self.member.asleep() {
            let asleep = "this machine sleeps until it fully wakes";
            return Ok(Attempt::Idle(Some(asleep.into())));
        }
        if joined.revoked {
            return Ok(Attempt::Idle(Some(
                "the hub revoked this machine's credential; run shoal network join to join it again"
                    .into(),
            )));
        }
        let route = route(settings.connect, &joined.membership);
        Ok(Attempt::Connect {
            joined: Box::new(joined),
            route,
        })
    }

    async fn keep_link(self: &Arc<Self>, daemon: &Arc<dyn Daemon>, attempt: Attempt) -> Kept {
        let stop = self.link_changed(&**daemon, &attempt);
        let plan = match self.link_plan(&**daemon, &attempt) {
            Ok(Some(plan)) => plan,
            Ok(None) => return Kept::Stopped,
            Err(error) => return self.link_failed(&error),
        };
        let route = plan.route.clone();
        let welcomed = match self.open_attempt(plan).await {
            Ok(Ok(opened)) => opened,
            Ok(Err(refused)) => {
                let refused = HubRefusal {
                    refused,
                    member: plan_member(&attempt),
                };
                return self.refused(daemon, &route, refused).await;
            }
            Err(error) => return self.link_failed(&error),
        };
        self.serve_hub(daemon, welcomed, &route, stop).await
    }

    fn link_plan(&self, daemon: &dyn Daemon, attempt: &Attempt) -> Result<Option<Plan>> {
        let Attempt::Connect { joined, route } = attempt else {
            return Ok(None);
        };
        Ok(Some(Plan {
            route: route.clone(),
            intent: Intent::Connect {
                member: joined.membership.member.clone(),
            },
            key: Identity::new(&joined.key)?,
            code: None,
            expected: Expected::Key(joined.hub_key.clone()),
            updates: self.updates(daemon),
        }))
    }

    async fn open_attempt(&self, plan: Plan) -> Result<Result<WelcomedLink, LinkRefused>> {
        let route = plan.route.clone();
        let (transport, opened) = self.open_link(plan).await?;
        let welcomed = match opened {
            Opened::Welcomed(welcomed) => welcomed,
            Opened::Refused(refused) => return Ok(Err(*refused)),
        };
        log!("hub: connected to {route} as {}", welcomed.member);
        let Welcomed {
            member,
            number,
            name,
            ..
        } = welcomed;
        // A rename a call of the link before told this machine never lands
        // after its welcome's name, since the welcome names this link.
        let link = self.member.next_link();
        let welcomed = member.clone();
        (self.store)
            .write(move |tx| membership::welcomed(tx, &welcomed, number, &name, link))
            .await?;
        Ok(Ok(WelcomedLink {
            transport,
            link,
            member,
        }))
    }

    // Another hub numbers this machine's spaces anew.
    pub(crate) fn serve_link(&self, calls: Arc<Calls>, link: LinkNumber, member: MemberId) {
        self.reported.forget();
        self.member.serve(calls, link, member);
        self.wake_outbox();
    }

    async fn serve_hub(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        welcomed: WelcomedLink,
        route: &Route,
        stop: impl Future<Output = ()>,
    ) -> Kept {
        let WelcomedLink {
            mut transport,
            link,
            member,
        } = welcomed;
        let records = match transport.take_channel().into_records() {
            Ok(records) => records,
            Err(error) => return self.link_failed(&error),
        };
        let (calls, served) = session::open(records, Side::Member, "the hub");
        self.serve_link(calls.clone(), link, member.clone());
        let answer = |call, answering| {
            (self.clone()).answer_from_hub(daemon.clone(), call, (calls.clone(), answering))
        };
        let serving = session::serve(served, &calls, &self.slow_record, answer, stop);
        let reporting = async {
            // Kept for removals to go by while the link is down.
            if let Err(error) = self.hub_directory(&**daemon).await {
                log!("hub: could not read the hub's directory: {error:#}");
            }
            let ask = async |call| calls.call(call).await;
            self.settle_unconfirmed(&**daemon, ask).await;
            tokio::select! {
                never = self.keep_reporting(&**daemon, &calls) => never,
                never = self.keep_reporting_alerts(&**daemon, &calls) => never,
                never = self.keep_following_alerts(&calls) => never,
                never = self.keep_sharing_polls(&calls) => never,
                never = self.keep_sharing_limits(&calls) => never,
                never = self.keep_following_pool(&calls) => never,
                never = self.keep_describing(&calls) => never,
                never = self.keep_packaging(&**daemon, &calls) => never,
                never = self.keep_sharing(daemon, &calls) => never,
                never = self.keep_pushing_records(&**daemon, &calls, &member) => never,
            }
        };
        let end = tokio::select! {
            end = serving => end,
            never = reporting => match never {},
        };
        let problem = match end {
            End::Stopped => return Kept::Stopped,
            End::Closed => format!("the hub at {route} closed the link"),
            End::Lost(error) => format!("lost the link to the hub at {route}: {error:#}"),
        };
        // The error may quote a frame no one authenticated.
        let problem = shown(&problem);
        log!("hub: {problem}");
        self.member.down(Some(problem));
        Kept::Served
    }

    fn link_changed<'a>(
        &'a self,
        daemon: &'a dyn Daemon,
        attempt: &Attempt,
    ) -> impl Future<Output = ()> + 'a {
        let mut reloaded = self.config.watch();
        let attempt = attempt.clone();
        async move {
            // A reload between reading the attempt and subscribing counts
            // as seen, so read the attempt again once subscribed.
            if self.link_attempt(daemon).await.ok().as_ref() != Some(&attempt) {
                return;
            }
            loop {
                tokio::select! {
                    () = self.member.wake.notified() => return,
                    changed = reloaded.changed() => {
                        if changed.is_err() {
                            return std::future::pending().await;
                        }
                        let now = self.link_attempt(daemon, ).await;
                        if now.ok().as_ref() != Some(&attempt) {
                            return;
                        }
                    }
                }
            }
        }
    }

    fn link_failed(&self, error: &anyhow::Error) -> Kept {
        let problem = shown(&format!("{error:#}"));
        log!("hub: {problem}");
        self.member.down(Some(problem));
        Kept::Failed
    }

    /// A revocation
    /// that came sealed, which only the hub can send, is recorded, so the
    /// link waits for a new join; a refusal of this machine's version, with
    /// the hub's signed, follows the hub to it in the background; any other
    /// refusal is tried again.
    async fn refused(
        self: &Arc<Self>,
        daemon: &Arc<dyn Daemon>,
        route: &Route,
        refused: HubRefusal<'_>,
    ) -> Kept {
        let HubRefusal {
            refused:
                LinkRefused {
                    refusal,
                    sealed,
                    hub_version,
                },
            member,
        } = refused;
        let text = shown(&refusal.message);
        let message = format!("The hub at {route} refused this machine: {text}");
        log!("hub: {message}");
        // Recorded before the problem shows, so a join that follows it finds
        // the membership revoked.
        if sealed
            && refusal.reason == RefusalReason::Revoked
            && let Some(member) = member
            && let Err(error) = self.record_revoked(member).await
        {
            log!("hub: could not record the revoked membership: {error:#}");
        }
        if let Some(hub) = hub_version {
            let release = crate::updating::HubRelease {
                version: shown(&hub.version),
                schema: hub.schema,
            };
            self.member.refused_for(&text, release.clone());
            self.follow_hub_meanwhile(daemon, member, release);
            return Kept::Failed;
        }
        self.member.down(Some(text));
        if sealed || self.member.unsealed_alert.due() {
            self.notify(
                &**daemon,
                About::named(None),
                AlertKind::HubRefused,
                message.to_string(),
            )
            .await;
        }
        Kept::Failed
    }

    async fn record_revoked(&self, member: &MemberId) -> Result<()> {
        let member = member.clone();
        (self.forget_hub_unless_joined(move |tx| membership::revoked(tx, &member))).await?;
        self.config.values().forget_all();
        Ok(())
    }

    pub(crate) async fn through_hub(&self, call: Call) -> Result<Reply> {
        self.hub_calls().await?.call(call).await
    }

    /// A link the loop opened as a member that a leave since
    /// forgot stays open until the link reads the membership again, and the
    /// hub would take a call over it as from that member.
    pub(crate) async fn through_hub_as(&self, member: &MemberId, call: Call) -> Result<Reply> {
        let Some(calls) = self.member.calls_as(member) else {
            anyhow::bail!("this machine has no link to the hub as {member}");
        };
        calls.call(call).await
    }

    pub async fn hub_calls(&self) -> Result<Arc<Calls>> {
        if let Some(calls) = self.member.calls() {
            return Ok(calls);
        }
        let joined = membership::load(&self.store.state());
        let problem = self.member.state.borrow().problem.clone();
        Err(unlinked(joined.is_some(), problem).into())
    }

    pub(super) async fn membership_role(&self) -> Result<Option<HubRole>> {
        let Some(joined) = membership::load(&self.store.state()) else {
            return Ok(None);
        };
        let connect = self.config.current().machine.hub.connect.clone();
        let route = route(connect, &joined.membership);
        let availability = *self.member.availability.lock().unwrap();
        let state = self.member.state.borrow();
        Ok(Some(HubRole::Member {
            membership: joined.membership,
            route,
            connected: state.open.is_some(),
            problem: state.problem.clone(),
            availability,
        }))
    }
}

/// A link that is down refuses as
/// an unreachable machine, which callers wait out, as across a hub restart.
fn unlinked(joined: bool, problem: Option<String>) -> Refused {
    match (joined, problem) {
        (false, _) => Refused::new(
            Reason::NotFound,
            "this machine is not the hub and joined none; run shoal network join, or set [machine.hub] enabled on the hub",
        ),
        (true, Some(problem)) => Refused::new(
            Reason::MachineUnreachable,
            format!("this machine is not connected to the hub: {problem}"),
        ),
        (true, None) => Refused::new(
            Reason::MachineUnreachable,
            "this machine is not connected to the hub yet",
        ),
    }
}

fn route(connect: Vec<String>, membership: &Membership) -> Route {
    match connect.is_empty() {
        true => membership.through.clone(),
        false => Route::Command(connect),
    }
}

#[cfg(test)]
mod tests;
