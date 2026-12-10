//! The hub's rollout of a release to its machines, as
//! `docs/design/hub.md` (Rollouts) describes: the stage, in which every
//! machine that follows stages the release, and the switch that ends it.
use std::{collections::VecDeque, sync::Arc, time::Duration};

use anyhow::Result;
use shoal_core::update::{
    self as update, HOMEBREW_UPGRADE, Installed, RELEASES, Release, Target, platform, way::way,
};
use shoal_daemon_base::notifications::About;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        HubUpdate, MemberKind,
        link::{Call, HubVersion, Reply},
        rollouts::{MachineStage, Rollout, Stage, StageEnd},
    },
};
use shoal_store::State;

use crate::{
    Hub,
    daemon::Daemon,
    log,
    members::record as members,
    refusal::{Reason, Refusal},
    time::UnixTime,
};
use decide::{Decision, Moment, Request, Staging, Step};
use record::{End, HubRollout};

pub(crate) mod decide;
pub(crate) mod record;
mod staging;

pub(crate) use staging::{homebrew_reaches, installed_version, upgraded};

/// How often the hub looks whether its rollout's stage ran out of time.
const TICK: Duration = Duration::from_secs(60);

/// As the hub: the steps its rollout's decisions left to run.
#[derive(Default)]
pub(crate) struct Rollouts {
    steps: std::sync::Mutex<VecDeque<Step>>,
    wake: tokio::sync::Notify,
    /// Held by whatever keeps or takes the release in the state directory,
    /// a stage or a switch, the hub's or a machine's, so one at a time does.
    pub(crate) kept_release: tokio::sync::Mutex<()>,
}

impl Rollouts {
    fn push(&self, steps: Vec<Step>) {
        if steps.is_empty() {
            return;
        }
        self.steps.lock().unwrap().extend(steps);
        self.wake.notify_one();
    }

    fn take(&self) -> Vec<Step> {
        self.steps.lock().unwrap().drain(..).collect()
    }
}

impl Hub {
    /// Roll `target` out to the hub's machines, as the hub: record the
    /// rollout, or keep the one that stages it already, and answer with it.
    pub async fn roll_out(&self, target: Target) -> Result<HubUpdate> {
        if cfg!(debug_assertions) {
            return Err(Refusal::new(
                Reason::NotReady,
                "the hub runs a development build, which rolls out no release",
            )
            .into());
        }
        let suffix = format!("-{}", platform()?);
        let release = Release::find(&self.http, RELEASES, &target, &suffix).await?;
        let current = record::get(&self.store.state()).cloned();
        let unreadable = unreadable(current.as_ref());
        match asked(&target, release.version(), (OWN_VERSION, unreadable))? {
            Some(version) => self.roll_out_version(version).await,
            None => Ok(self.update_view(current)),
        }
    }

    /// Roll the release `version` out, as [`Hub::roll_out`] does.
    pub(crate) async fn roll_out_version(&self, version: &str) -> Result<HubUpdate> {
        let hub = self.own_member().await?;
        let target = version.to_owned();
        let request = move |current: Option<&HubRollout>| {
            decide::request(
                current,
                Request {
                    target: &target,
                    running: OWN_VERSION,
                    hub: &hub,
                    now: UnixTime::now(),
                },
            )
        };
        let rollout = self.decide_rollout(request).await?;
        if let Some(rollout) = &rollout
            && rollout.target == version
        {
            log!("hub: rolling Shoal {version} out to the network");
        }
        Ok(self.update_view(rollout))
    }

    /// What `shoal update` reports of `rollout`.
    fn update_view(&self, rollout: Option<HubRollout>) -> HubUpdate {
        let state = self.store.state();
        let name = |member: &MemberId| machine_name(&state, member);
        HubUpdate {
            running: OWN_VERSION.to_owned(),
            rollout: rollout.map(|rollout| view(&rollout, name)),
            restarts: self.member.restarts(),
        }
    }

    /// Apply `decide` to the rollout recorded, queue its steps and wake
    /// the rollout's loop, returning the rollout it leaves.
    async fn decide_rollout(
        &self,
        decide: impl FnOnce(Option<&HubRollout>) -> Decision + Send + 'static,
    ) -> Result<Option<HubRollout>> {
        let (rollout, steps) = self
            .store
            .write(move |tx| {
                let Decision { record, steps } = decide(record::get(&tx.state()));
                Ok((record::apply(tx, record), steps))
            })
            .await?;
        self.rollouts.push(steps);
        Ok(rollout)
    }

    /// The machines whose links are open now, apart from the hub's own.
    fn linked_machines(&self) -> Vec<MemberId> {
        let state = self.store.state();
        let mut connected: Vec<MemberId> = (self.links.connected().into_iter())
            .filter(|id| {
                members::get(&state, id).is_some_and(|member| member.kind == MemberKind::Machine)
            })
            .collect();
        connected.sort();
        connected
    }

    /// Apply `decide`, which reads the moment as the hub's machines and
    /// clock stand now, to the rollout recorded.
    async fn decide_rollout_now(
        &self,
        decide: impl FnOnce(Option<&HubRollout>, Moment<'_>) -> Decision + Send + 'static,
    ) -> Result<Option<HubRollout>> {
        let hub = self.own_member().await?;
        let connected = self.linked_machines();
        let decide = move |current: Option<&HubRollout>| {
            let moment = Moment {
                hub: &hub,
                connected: &connected,
                now: UnixTime::now(),
            };
            decide(current, moment)
        };
        self.decide_rollout(decide).await
    }

    /// As the hub: hear that `member` reported `stage` for the rollout to
    /// `version`.
    pub(crate) async fn hear_staged(
        &self,
        member: &MemberId,
        version: String,
        stage: Stage,
    ) -> Result<()> {
        let member = member.clone();
        let decide = move |current: Option<&HubRollout>, moment: Moment<'_>| {
            decide::reported(current, (&member, &version, stage), moment)
        };
        self.decide_rollout_now(decide).await?;
        Ok(())
    }

    /// As the hub: tell the machine `member`, whose link just opened, of
    /// the stage under way.
    pub(crate) async fn rollout_connected(&self, member: &MemberId) {
        if !self.stage_runs() {
            return;
        }
        let member = member.clone();
        let decide = move |current: Option<&HubRollout>| decide::connected(current, &member);
        if let Err(error) = self.decide_rollout(decide).await {
            log!("hub: could not tell a machine of the rollout under way: {error:#}");
        }
    }

    /// Whether this daemon holds its restart onto a replaced executable
    /// for a rollout: as the hub, while its stage runs; as a machine of a
    /// hub, while it holds a release the hub stages.
    pub fn holds_restart(&self, daemon: &dyn Daemon) -> bool {
        match self.is_hub(daemon) {
            true => self.stage_runs(),
            false => self.member.stage_notice().is_some(),
        }
    }

    /// As the hub: whether its rollout's stage runs.
    fn stage_runs(&self) -> bool {
        let state = self.store.state();
        record::get(&state).is_some_and(|rollout| rollout.end.is_none())
    }

    /// As the hub: roll out the release that replaced the executable of a
    /// hub Homebrew installed, which then counts as staged on the hub.
    pub async fn executable_replaced(&self, daemon: &dyn Daemon) {
        if !self.is_hub(daemon) || !matches!(Installed::current(), Ok(Installed::Homebrew)) {
            return;
        }
        let version = match staging::installed_version().await {
            Ok(version) if version != OWN_VERSION => version,
            Ok(_) => return,
            Err(error) => {
                log!("hub: the release Homebrew installed was not read: {error:#}");
                return;
            }
        };
        if let Err(error) = self.roll_out_version(&version).await {
            log!("hub: could not roll out Shoal {version}, which Homebrew installed: {error:#}");
        }
    }

    /// As the hub: run its rollout's steps as its decisions leave them,
    /// and end the stage once it runs out of time.
    pub(crate) async fn keep_rolling_out(self: &Arc<Self>, daemon: &Arc<dyn Daemon>) {
        let mut resumed = false;
        loop {
            if self.is_hub(&**daemon) {
                if !resumed {
                    resumed = true;
                    self.resume_rollout().await;
                }
                if self.stage_runs()
                    && let Err(error) = self.decide_rollout_now(decide::tick).await
                {
                    log!("hub: could not look at the rollout's stage: {error:#}");
                }
                for step in self.rollouts.take() {
                    self.clone().run_step(daemon.clone(), step);
                }
            }
            let _ = tokio::time::timeout(TICK, self.rollouts.wake.notified()).await;
        }
    }

    /// Take the rollout up again after the hub's daemon started.
    async fn resume_rollout(&self) {
        let resumed = |current: Option<&HubRollout>| decide::resumed(current, OWN_VERSION);
        if let Err(error) = self.decide_rollout(resumed).await {
            log!("hub: could not take its rollout up again: {error:#}");
        }
    }

    /// Run `step`, apart from the loop, since a stage takes long.
    fn run_step(self: Arc<Self>, daemon: Arc<dyn Daemon>, step: Step) {
        tokio::spawn(async move {
            match step {
                Step::StageOwn { version } => self.stage_own(&*daemon, version).await,
                Step::Notify { members } => self.notify_stage(members).await,
                Step::Cancel { members, version } => {
                    self.tell_machines(members, || Call::StageCancelled {
                        version: version.clone(),
                    })
                    .await
                }
                Step::TellCancelled {
                    version,
                    member,
                    stage,
                } => {
                    self.tell_cancelled(&*daemon, &version, &member, &stage)
                        .await
                }
                Step::Switch => self.switch(&*daemon).await,
            }
        });
    }

    /// Stage `version` for the hub itself, then decide what that found.
    async fn stage_own(&self, daemon: &dyn Daemon, version: String) {
        let still = || {
            let state = self.store.state();
            record::get(&state)
                .is_some_and(|rollout| rollout.target == version && rollout.end.is_none())
        };
        let _turn = self.rollouts.kept_release.lock().await;
        if !still() {
            return;
        }
        let way =
            Installed::current().map(|installed| way(true, cfg!(debug_assertions), installed));
        let mut staging = self.stage_here(&version, way).await;
        if staging == Staging::Not(Stage::Upgrade) {
            self.decide_own(&version, staging).await;
            let message = format!(
                "The hub rolls Shoal {version} out to the network, and Homebrew installed Shoal on the hub: run {HOMEBREW_UPGRADE} there"
            );
            self.notify(daemon, About::named(None), AlertKind::Rollout, message)
                .await;
            match staging::upgraded(&version, still).await {
                Some(upgraded) => staging = upgraded,
                None => return,
            }
        }
        self.decide_own(&version, staging).await;
    }

    /// Decide the hub's own `staging` of `version`.
    async fn decide_own(&self, version: &str, staging: Staging) {
        let state = self.store.state_version();
        let version = version.to_owned();
        let decide = move |current: Option<&HubRollout>, moment: Moment<'_>| {
            decide::own_staged(current, (&version, staging), state, moment)
        };
        if let Err(error) = self.decide_rollout_now(decide).await {
            log!("hub: could not record its own stage of the rollout: {error:#}");
        }
    }

    /// Send each of `members` the notice of the rollout's stage, signed
    /// for each.
    async fn notify_stage(&self, members: Vec<MemberId>) {
        let state = self.store.state();
        let Some((version, schema)) = (record::get(&state))
            .and_then(|rollout| Some((rollout.target.clone(), rollout.schema?)))
        else {
            return;
        };
        let identity = match self.hub_identity().await {
            Ok(identity) => identity,
            Err(error) => {
                log!("hub: could not sign the rollout's notice: {error:#}");
                return;
            }
        };
        for member in members {
            let release = HubVersion {
                version: version.clone(),
                schema,
                key: identity.public.clone(),
                signature: identity.sign(&HubVersion::staged(&version, schema, &member)),
            };
            self.tell_machines(vec![member], || Call::Stage {
                release: release.clone(),
            })
            .await;
        }
    }

    /// Send `call` to each of `members` whose link is open.
    async fn tell_machines(&self, members: Vec<MemberId>, call: impl Fn() -> Call) {
        for member in members {
            let Some(calls) = self.links.calls(&member) else {
                continue;
            };
            match calls.call(call()).await {
                Ok(Reply::Delivered) => {}
                Ok(reply) => log!("hub: {member} answered the rollout with {reply:?}"),
                Err(error) => log!("hub: could not tell {member} of the rollout: {error:#}"),
            }
        }
    }

    /// Tell the user that `member`'s `stage` stopped the rollout to
    /// `version` before any machine switched.
    async fn tell_cancelled(
        &self,
        daemon: &dyn Daemon,
        version: &str,
        member: &MemberId,
        stage: &Stage,
    ) {
        let name = machine_name(&self.store.state(), member);
        let message = format!(
            "The hub stopped rolling out Shoal {version} before any machine switched to it: {}",
            why_cancelled(&name, version, stage)
        );
        log!("hub: {message}");
        self.notify(daemon, About::named(None), AlertKind::Rollout, message)
            .await;
    }

    /// Switch the hub to the release its rollout staged: install it over
    /// a downloaded installation, onto which its daemon then restarts, as
    /// it restarts onto the release Homebrew installed. Its machines
    /// follow once it refuses them.
    async fn switch(&self, daemon: &dyn Daemon) {
        let Some(version) =
            (record::get(&self.store.state())).map(|rollout| rollout.target.clone())
        else {
            return;
        };
        log!("hub: the stage of Shoal {version} ended; switching to it");
        // A stage of a newer request keeps its release where this one's is.
        let _turn = self.rollouts.kept_release.lock().await;
        match self.install_kept(&version).await {
            Ok(()) if self.member.restarts() => {}
            Ok(()) => {
                let message = format!(
                    "The hub switches to Shoal {version}, but its daemon runs in the foreground: restart it"
                );
                log!("hub: {message}");
                self.notify(daemon, About::named(None), AlertKind::Rollout, message)
                    .await;
            }
            Err(error) => self.switch_failed(version, &error).await,
        }
    }

    /// Record that the switch to `version` failed with `error`, which ends
    /// the rollout and tells the user.
    async fn switch_failed(&self, version: String, error: &anyhow::Error) {
        let error = crate::shown(&format!("could not install it: {error:#}"));
        let failed =
            move |current: Option<&HubRollout>| decide::switch_failed(current, &version, error);
        if let Err(error) = self.decide_rollout(failed).await {
            log!("hub: could not record its failed switch: {error:#}");
        }
    }
}

/// The version of the Shoal this daemon runs.
const OWN_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The release `rollout` rolled out, when a machine cancelled it since it
/// cannot read that release's state. A failure, as of a download, is no
/// such release: the next request may succeed.
fn unreadable(rollout: Option<&HubRollout>) -> Option<&str> {
    let rollout = rollout?;
    let cancelled = matches!(
        rollout.end,
        Some(End::Cancelled {
            stage: Stage::CantRead { .. },
            ..
        })
    );
    cancelled.then_some(rollout.target.as_str())
}

/// The release to roll out for `target`, whose lookup `found`, on a hub
/// that runs `running`, whose last rollout, of `cancelled`, a machine
/// cancelled for its state. The latest release asks for nothing unless it
/// is newer, so the hourly check never ends a stage of an older one, nor
/// unless another than the one a machine cannot read, so it never stages
/// that one again and again. Naming the release asks for it again.
fn asked<'a>(
    target: &Target,
    found: &'a str,
    (running, cancelled): (&str, Option<&str>),
) -> Result<Option<&'a str>> {
    match target {
        Target::Latest if !update::is_newer(found, running)? || cancelled == Some(found) => {
            Ok(None)
        }
        Target::Latest | Target::Exact(_) => Ok(Some(found)),
    }
}

/// What the user reads of `name`'s `stage`, which stopped the rollout to
/// `version`.
fn why_cancelled(name: &str, version: &str, stage: &Stage) -> String {
    match stage {
        Stage::CantRead { state } => format!(
            "{name} keeps state at version {state}, which Shoal {version} is too old to read; roll out a newer release"
        ),
        Stage::Failed { error } => format!("{name} could not stage it: {error}"),
        Stage::WontFollow { why } => format!("{name} does not take it: {why}"),
        Stage::Staging | Stage::Staged | Stage::Upgrade => format!("{name} stopped it"),
    }
}

/// The name the hub keeps for the machine `member`.
fn machine_name(state: &State, member: &MemberId) -> String {
    members::get(state, member)
        .map(|member| member.stored.name.clone())
        .unwrap_or_else(|| member.to_string())
}

/// The rollout as `shoal update` and `shoal network ls` show it, naming each
/// machine by `name`: the hub's own machine first, then the others by
/// name.
fn view(rollout: &HubRollout, name: impl Fn(&MemberId) -> String) -> Rollout {
    let mut machines: Vec<MachineStage> = (rollout.machines.iter())
        .map(|(member, stage)| MachineStage {
            member: member.clone(),
            name: name(member),
            hub: *member == rollout.hub,
            stage: stage.clone(),
        })
        .collect();
    machines.sort_by(|a, b| (!a.hub, &a.name).cmp(&(!b.hub, &b.name)));
    let end = (rollout.end.as_ref()).map(|end| match end {
        End::Switch => StageEnd::Switch,
        End::Cancelled { member, stage } => StageEnd::Cancelled {
            member: member.clone(),
            name: name(member),
            stage: stage.clone(),
        },
    });
    Rollout {
        target: rollout.target.clone(),
        schema: rollout.schema,
        started_at: rollout.started_at,
        machines,
        end,
    }
}

/// The rollout the hub records, as [`view`] shows it.
pub(crate) fn recorded(state: &State) -> Option<Rollout> {
    record::get(state).map(|rollout| view(rollout, |member| machine_name(state, member)))
}

#[cfg(test)]
mod tests;
