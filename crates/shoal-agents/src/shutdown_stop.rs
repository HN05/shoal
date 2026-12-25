use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_selectors::Selector;
use std::{collections::HashSet, time::Duration};

use anyhow::Result;
use futures_util::future::join_all;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::hub::packages::{Destination, Handed, Handing, Leaving};
use tokio::time::Instant;

use crate::Agents;
use crate::alerting::Alerting;
use crate::daemon::Daemon;
use crate::execution::recovery::Saved;
use crate::executions::StopRequest;
use crate::follow_ups::{Call, FollowUps};
use crate::log;
use crate::model::Space;
use crate::protocol::QueuedLaunches;
use crate::queue::Ending;
use shoal_daemon_base::alerts::{About, AlertKind, NewAlert};
use shoal_daemon_base::jobs::JobStop;
use shoal_protocol::space_names::SpaceSelector;

#[derive(Default)]
pub struct StoppedSpaces {
    pub spaces: Vec<Space>,
    /// Otherwise work may also stop elsewhere, as the daemon's last stop of
    /// what still runs as it exits saves it.
    pub every: bool,
}

impl StoppedSpaces {
    pub fn none() -> Self {
        Self {
            spaces: Vec::new(),
            every: true,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Shutdown {
    System,
    /// As a logout or a service manager's stop sends.
    Daemon,
    Away,
    Sleep,
    Pause,
}

impl Shutdown {
    fn cause(self) -> EndCause {
        match self {
            Self::System => EndCause::Shutdown,
            Self::Daemon => EndCause::DaemonStop,
            Self::Away => EndCause::WalkedAway,
            Self::Sleep => EndCause::MachineSleep,
            Self::Pause => EndCause::MachinePause,
        }
    }

    fn request(self) -> StopRequest {
        StopRequest::shutdown(self.cause())
    }

    fn moment(self) -> &'static str {
        match self {
            Self::System => "before the system shut down",
            Self::Daemon => "before the Shoal daemon stopped",
            Self::Away => "once you walked away from this machine",
            Self::Sleep => "before this machine slept",
            Self::Pause => "as you paused this machine",
        }
    }

    fn notification(self) -> AlertKind {
        match self {
            Self::System => AlertKind::SystemShutdown,
            Self::Daemon => AlertKind::DaemonStopped,
            Self::Away | Self::Sleep | Self::Pause => AlertKind::HandedOver,
        }
    }

    /// As the system or the daemon shuts down, not as the user walks away or
    /// pauses the machine, or it sleeps.
    fn ends_work(self) -> bool {
        matches!(self, Self::System | Self::Daemon)
    }

    /// A walk-away's or a sleep's leaves the spaces it does not hand over to
    /// the sleep.
    fn stops_every_space(self) -> bool {
        matches!(self, Self::System | Self::Daemon | Self::Pause)
    }

    /// The daemon's own end leaves jobs to the next daemon, since the forge's
    /// runner does their work, and a machine its user left runs them until it
    /// sleeps.
    fn ends_jobs(self) -> Option<JobStop> {
        match self {
            Self::System => Some(JobStop::SystemShutdown),
            Self::Pause => Some(JobStop::Pause),
            Self::Daemon | Self::Away | Self::Sleep => None,
        }
    }

    fn resumes_when(self) -> &'static str {
        match self {
            Self::Pause => " once shoal unpause admits work again",
            Self::System | Self::Daemon | Self::Away | Self::Sleep => "",
        }
    }

    /// `None` as it shuts down, when it tells the hub instead and keeps its
    /// spaces.
    fn leaving(self) -> Option<Leaving> {
        match self {
            Self::Pause => Some(Leaving::Paused),
            Self::Away | Self::Sleep => Some(Leaving::Away),
            Self::System | Self::Daemon => None,
        }
    }
}

impl Agents {
    pub async fn stop_for_system_shutdown(&self, daemon: &dyn Daemon, window: Duration) {
        let window = HandoverWindow::Shared(window);
        (self.stop_for_shutdown_of(daemon, Shutdown::System, window)).await;
    }

    /// Each wrapper saves its agent before the stop and requests the restores
    /// that need no user. The agent queue stays held until a system shutdown is
    /// cancelled, so nothing starts again before it. An update waits for the
    /// stop. Once a stop before a shutdown finished, later ones wait for it and
    /// leave the work alone, while a hand-over after a walk-away or before a
    /// sleep still leaves a later shutdown its stop.
    pub async fn stop_for_shutdown_of(
        &self,
        daemon: &dyn Daemon,
        shutdown: Shutdown,
        window: HandoverWindow,
    ) -> StoppedSpaces {
        let started = Instant::now();
        let finished = self.shutdown_stopped.lock().await;
        if *finished {
            return StoppedSpaces::default();
        }
        // A CI job's runner stops with its job, which ends apart.
        let left = daemon.jobs().job_spaces().await;
        // Held before the plan reads the spaces, so no launch it finds
        // waiting starts here before the hand-over sends it.
        self.suspend_queue(true).await;
        let leave = self.plan_leaving(daemon, shutdown).await;
        // Read before the stop, which leaves no agent running to tell.
        let alerting = self.alerting().await;
        // Before the stop ends them, so their ends deliver nothing here.
        let carried = leave.handed_ids();
        self.carry_runs(carried.clone()).await;
        let stops = |space: &Space| {
            !left.contains(&space.id) && (shutdown.stops_every_space() || leave.hands_over(space))
        };
        let ending = if shutdown.ends_work() {
            let ends = |space: &SpaceId| !left.contains(space);
            (self.agent_queue).end_waiting_commands(ends, &shutdown.cause())
        } else {
            Vec::new()
        };
        let spaces = self.stop_every_target(daemon, shutdown.moment(), stops, |space| async move {
            self.stop_keeping_restores(daemon, &SpaceSelector::id(&space), shutdown.request())
                .await
        });
        let jobs = async {
            if let Some(why) = shutdown.ends_jobs() {
                daemon.job_stops().stop_jobs_to_rerun(why).await;
            }
        };
        let kept = kept(ending, window.keeping_deadline(started));
        let (stopped, (), ()) = tokio::join!(spaces, jobs, kept);
        // A shutdown during a hand-over once the user walked away or paused
        // the machine, or before a sleep, goes ahead, leaving alone the
        // spaces under way.
        let latch = shutdown.ends_work().then_some(finished);
        let deadline = window.deadline(started);
        let told = Stopping {
            shutdown,
            alerting,
            stopped: &stopped.spaces,
        };
        // A shutdown hands nothing over, and its news goes with the packages
        // it sends the hub.
        if shutdown.ends_work() {
            self.tell_stop(daemon, &told, &[]).await;
        }
        let handed = self.leave(daemon, deadline, leave).await;
        self.uncarry_stayed(daemon, carried, &handed).await;
        if !shutdown.ends_work() {
            self.tell_stop(daemon, &told, &handed).await;
        }
        if let Some(mut finished) = latch {
            *finished = true;
        }
        stopped
    }

    /// Read before the stop leaves no agent working.
    async fn plan_leaving(&self, daemon: &dyn Daemon, shutdown: Shutdown) -> Leave {
        let busy = self
            .spaces_to_hand_over(daemon)
            .await
            .unwrap_or_else(|error| {
                log!("hand-over: the spaces with something to do are unreadable: {error:#}");
                HashSet::new()
            });
        leave_plan(shutdown, busy)
    }

    /// An agent that started while the snapshot before the stop was read, which
    /// showed it nowhere, had reported no turn, so it is among them.
    async fn work_the_stop_saved(&self, daemon: &dyn Daemon) -> HashSet<SpaceId> {
        let saved = async {
            let present = daemon.spaces().present_spaces().await?;
            self.stopped_mid_turn(&present).await
        };
        saved.await.unwrap_or_else(|error| {
            log!("stop: the work it saved is unreadable: {error:#}");
            HashSet::new()
        })
    }

    async fn uncarry_stayed(
        &self,
        daemon: &dyn Daemon,
        carried: Vec<SpaceId>,
        handed: &[(Space, Handed)],
    ) {
        let went: HashSet<&SpaceId> = (handed.iter())
            .filter(|(_, handed)| !matches!(handed, Handed::Stayed(_)))
            .map(|(space, _)| &space.id)
            .collect();
        for id in carried.iter().filter(|id| !went.contains(id)) {
            self.uncarry_runs(daemon, id).await;
        }
    }

    /// Adds the spaces whose work the stop saved, which the read before it may
    /// have missed.
    async fn leave(
        &self,
        daemon: &dyn Daemon,
        deadline: Instant,
        leave: Leave,
    ) -> Vec<(Space, Handed)> {
        match leave {
            Leave::HandOver(Handing(mut busy), leaving) => {
                busy.extend(self.work_the_stop_saved(daemon).await);
                (self.hand_over(daemon, deadline, Handing(busy), leaving)).await
            }
            Leave::ShutDown { mut busy } => {
                busy.extend(self.work_the_stop_saved(daemon).await);
                daemon.handovers().announce_shutdown(deadline, busy).await;
                Vec::new()
            }
        }
    }

    pub async fn stay(&self, daemon: &dyn Daemon) {
        *self.shutdown_stopped.lock().await = false;
        self.suspend_queue(false).await;
        self.retire_handed_over(daemon).await;
    }

    /// A shutdown's stop that ran since keeps its hold on the queue. Only the
    /// check and the queue's release hold the stop's latch, so a shutdown
    /// meanwhile does not wait for the hub.
    pub(crate) async fn stay_unless_shut_down(&self, daemon: &dyn Daemon) {
        {
            let finished = self.shutdown_stopped.lock().await;
            if *finished {
                return;
            }
            self.suspend_queue(false).await;
        }
        self.retire_handed_over(daemon).await;
    }

    async fn retire_handed_over(&self, daemon: &dyn Daemon) {
        daemon.handovers().stay().await;
    }

    pub async fn stop_every_target<F, Fut>(
        &self,
        daemon: &dyn Daemon,
        moment: &str,
        stops: impl Fn(&Space) -> bool,
        stop: F,
    ) -> StoppedSpaces
    where
        F: Fn(SpaceId) -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        let _operation = self.gates.operation().await;
        self.suspend_queue(true).await;
        let targets = match self.stop_targets(daemon, QueuedLaunches::Keep).await {
            Ok(targets) => targets,
            Err(error) => {
                log!("stop {moment}: running spaces unavailable: {error:#}");
                return StoppedSpaces::default();
            }
        };
        let targets: Vec<Space> = targets.into_iter().filter(|space| stops(space)).collect();
        let results = join_all(targets.iter().map(|space| stop(space.id.clone()))).await;
        let mut stopped = StoppedSpaces::none();
        for (space, result) in targets.into_iter().zip(results) {
            match result {
                Ok(()) => stopped.spaces.push(space),
                Err(error) => {
                    stopped.every = false;
                    self.notify_stop_failed(daemon, moment, &space, &error)
                        .await;
                }
            }
        }
        stopped
    }

    async fn notify_stop_failed(
        &self,
        daemon: &dyn Daemon,
        moment: &str,
        space: &Space,
        error: &anyhow::Error,
    ) {
        log!("stop {moment}: {} not stopped: {error:#}", &space.name);
        self.follow_up(
            daemon,
            FollowUps::call(Call::AboutSpace(
                space.name.clone(),
                space.id.clone(),
                AlertKind::StopFailed,
                format!("Could not stop tracked executions {moment}: {error:#}"),
            )),
        )
        .await;
    }

    /// The hub's hand-over cancels the restores of a space that leaves, so it
    /// does not come back at boot, where this machine retires it once the hub
    /// names it.
    async fn hand_over(
        &self,
        daemon: &dyn Daemon,
        deadline: Instant,
        handing: Handing,
        leaving: Leaving,
    ) -> Vec<(Space, Handed)> {
        daemon
            .handovers()
            .hand_over(deadline, handing, leaving)
            .await
    }

    async fn tell_stop(
        &self,
        daemon: &dyn Daemon,
        stopping: &Stopping<'_>,
        handed: &[(Space, Handed)],
    ) {
        let Stopping {
            shutdown,
            alerting,
            stopped,
        } = stopping;
        let (shutdown, moment) = (*shutdown, shutdown.moment());
        let alerting = alerting.clone().without(&went(handed));
        let report = self.stopped_report(shutdown, stopped, handed).await;
        let (stopped, step) = report.unzip();
        let handed =
            (!handed.is_empty()).then(|| format!("Handed over {moment}: {}", handovers(handed)));
        let told: Vec<String> = stopped.into_iter().chain(handed).collect();
        if told.is_empty() {
            return;
        }
        let mut news = NewAlert::shoal(shutdown.notification(), About::default(), told.join(". "));
        news.owner_step = step.flatten();
        let recorded = self.store.write(move |tx| alerting.notify(tx, news));
        match recorded.await {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => log!("news of the stop {moment} not recorded: {error:#}"),
        }
    }

    async fn stopped_report(
        &self,
        shutdown: Shutdown,
        stopped_spaces: &[Space],
        handed: &[(Space, Handed)],
    ) -> Option<(String, Option<String>)> {
        if stopped_spaces.is_empty() {
            return None;
        }
        let count = stopped_spaces.len();
        let spaces = if count == 1 { "space" } else { "spaces" };
        let moment = shutdown.moment();
        let stopped = format!("Stopped work in {count} {spaces} {moment}");
        let here = staying(stopped_spaces, handed);
        if here.is_empty() {
            return Some((stopped, None));
        }
        let when = shutdown.resumes_when();
        Some(match resume_commands(&self.awaiting_restore(&here).await) {
            Some(commands) => {
                let step = format!("Continue the stopped work with {commands}{when}");
                (stopped, Some(step))
            }
            None => {
                let restored = format!("{stopped}; the agent queue restores its agents{when}");
                (restored, None)
            }
        })
    }

    pub async fn awaiting_restore<'a>(&self, stopped: &'a [Space]) -> Vec<&'a Space> {
        let queued = self
            .queued_stopped_restores()
            .await
            .unwrap_or_else(|error| {
                log!("shutdown stop: agent queue unavailable: {error:#}");
                HashSet::new()
            });
        let mut awaiting = Vec::new();
        for space in stopped {
            let waits = async {
                let saved = self.saved(&space.id).await?;
                let requested = match space.done() {
                    true => HashSet::new(),
                    false => self.restore_requested(&space.id).await?,
                };
                anyhow::Ok(waits_for_resume(&saved, &requested, &queued))
            };
            let waits = waits.await;
            let waits = waits.unwrap_or_else(|error| {
                log!(
                    "shutdown stop: stopped work of {} unreadable: {error:#}",
                    &space.name
                );
                true
            });
            if waits {
                awaiting.push(space);
            }
        }
        awaiting
    }
}

/// A done space's requests wait for `shoal resume` to name it, so its caller
/// requests none.
pub fn waits_for_resume(
    saved: &Saved,
    requested: &HashSet<ExecutionId>,
    queued: &HashSet<ExecutionId>,
) -> bool {
    !saved.commands.is_empty()
        || (saved.agents.iter().chain(&saved.sessions))
            .any(|agent| !requested.contains(&agent.id) && !queued.contains(&agent.id))
}

/// Leaves out the spaces the hub's record says an earlier hand-over sent.
fn leave_plan(shutdown: Shutdown, busy: HashSet<SpaceId>) -> Leave {
    match shutdown.leaving() {
        Some(leaving) => Leave::HandOver(Handing(busy), leaving),
        None => Leave::ShutDown { busy },
    }
}

struct Stopping<'a> {
    shutdown: Shutdown,
    alerting: Alerting,
    stopped: &'a [Space],
}

enum Leave {
    HandOver(Handing, Leaving),
    ShutDown { busy: HashSet<SpaceId> },
}

impl Leave {
    fn hands_over(&self, space: &Space) -> bool {
        matches!(self, Self::HandOver(handing, _) if handing.takes(space))
    }

    fn handed_ids(&self) -> Vec<SpaceId> {
        match self {
            Self::HandOver(Handing(spaces), _) => spaces.iter().cloned().collect(),
            Self::ShutDown { .. } => Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum HandoverWindow {
    /// As logind's delay limit does, but a moment for the user's notification.
    Shared(Duration),
    /// The service manager's stop timeout leaves it besides the daemon's own
    /// drain.
    Own(Duration),
    /// By then the platform sleeps.
    Until(Instant),
}

impl HandoverWindow {
    fn deadline(self, started: Instant) -> Instant {
        match self {
            Self::Shared(window) => started + window.saturating_sub(HANDOVER_MARGIN),
            Self::Own(budget) => Instant::now() + budget,
            Self::Until(deadline) => deadline,
        }
    }

    /// Within a window that counts from the stop, it takes at most half what the
    /// stop leaves the hand-over, so the rest sends it.
    fn keeping_deadline(self, started: Instant) -> Instant {
        let limit = started + KEEPING_LIMIT;
        match self {
            Self::Own(_) => limit,
            Self::Shared(_) | Self::Until(_) => {
                let left = self.deadline(started).saturating_duration_since(started);
                limit.min(started + left / 2)
            }
        }
    }
}

const HANDOVER_MARGIN: Duration = Duration::from_secs(1);

/// Takes a message to each wrapper and its answer.
const KEEPING_LIMIT: Duration = Duration::from_secs(5);

async fn kept(ending: Vec<Ending>, deadline: Instant) {
    if tokio::time::timeout_at(deadline, join_all(ending))
        .await
        .is_err()
    {
        log!("stop: a waiting command it ended was not kept in time");
    }
}

fn staying(stopped: &[Space], handed: &[(Space, Handed)]) -> Vec<Space> {
    let went = went(handed);
    (stopped.iter())
        .filter(|space| !went.contains(&space.id))
        .cloned()
        .collect()
}

fn went(handed: &[(Space, Handed)]) -> HashSet<SpaceId> {
    (handed.iter())
        .filter(|(_, handed)| handed.left())
        .map(|(space, _)| space.id.clone())
        .collect()
}

fn handovers(handed: &[(Space, Handed)]) -> String {
    let each = handed.iter().map(|(space, handed)| {
        let (name, number) = (&space.name, space.number);
        match handed {
            Handed::Went(destination) => format!("{name} ({number}) went to {}", went_to(destination), number = Selector::from(number)),
            Handed::Unconfirmed(destination) => format!(
                "{name} ({number}) may have gone to {}, which the hub did not confirm in time, as shoal list shows once this machine is back",
                went_to(destination), number = Selector::from(number)
            ),
            Handed::Stayed(why) => format!("{name} ({number}) stays here: {why}", number = Selector::from(number)),
        }
    });
    each.collect::<Vec<_>>().join("; ")
}

fn went_to(destination: &Destination) -> String {
    match destination {
        Destination::Machine(decision) => format!("machine {}", decision.name),
        Destination::Hub => {
            "the hub, which continues it once a machine that can launch its agent has room".into()
        }
    }
}

/// `shoal resume --all` skips done spaces, so they are named.
pub fn resume_commands(waiting: &[&Space]) -> Option<String> {
    let (done, open): (Vec<&Space>, Vec<&Space>) = waiting.iter().partition(|space| space.done());
    let mut commands = Vec::new();
    if !open.is_empty() {
        commands.push("shoal resume --all".to_owned());
    }
    if !done.is_empty() {
        let numbers: Vec<String> = done
            .iter()
            .map(|space| Selector::from(space.number).to_string())
            .collect();
        commands.push(format!("shoal resume {}", numbers.join(" ")));
    }
    (!commands.is_empty()).then(|| commands.join(" and "))
}

#[cfg(test)]
mod tests;
