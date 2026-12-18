//! A `shoal run` command's admission: the command waits until the daemon
//! admits it at the memory its earlier runs estimate, telling the user what
//! it waits for, and holds its admission while it runs, reporting what it
//! holds and, as it ends, what it used, until the daemon says it recorded
//! that. Protection's stop ends the run, which runs again once it fits,
//! however often it is stopped. Higher-ranked work may pause the run
//! instead, which its scope's watch carries out, and a run that fails after
//! a pause counts as stopped.
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::{Context as _, Result, bail};
use backon::ExponentialBuilder;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::{
    byte_counts::ByteCount,
    runs::{AdmissionFrame, AdmitAs, BuildToolName, CommandKey, Configured, RunReport, Tokens},
    space_names::SpaceSelector,
    time::UnixTime,
};
use shoal_retry::Delays;
use tokio::{
    signal::{
        self,
        unix::{Signal, SignalKind},
    },
    sync::{oneshot, watch},
    task::JoinHandle,
};

use crate::client::{
    connection::{CommandPaths, stream_closed},
    output::queue::command_held_label,
    queue::CommandAdmission,
};
use crate::protocol::timing;

use super::curve_reads::{ReadPeaks, ReadReports};
use super::jobs::{Concurrent, Jobs};

/// How often the wrapper tells the daemon what its command holds.
const USING_INTERVAL: Duration = Duration::from_secs(5);

/// The waits before the wrapper asks again for the admission a daemon lost,
/// or sends again the end the daemon did not acknowledge. They are spread,
/// so the wrappers of a restarted daemon do not all ask at once.
fn retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(30))
        .with_jitter()
}

/// A `shoal run` command the daemon admits by its memory.
#[derive(Debug, Clone)]
pub struct CommandRun {
    pub directory: Option<std::path::PathBuf>,
    pub key: CommandKey,
    /// What the configured command `key` names runs as.
    pub configured: Option<Configured>,
    /// Run it at once, whatever the limits.
    pub now: bool,
}

/// An admitted run, which the wrapper's supervision of it shares.
#[derive(Clone)]
pub(super) struct Admission(Arc<Shared>);

struct Shared {
    /// What the command holds now, in bytes.
    using: watch::Sender<u64>,
    /// What the paused command holds in swap, which `using` leaves out.
    swapped: watch::Sender<u64>,
    /// What of `using` is active page cache, which outlasts the command.
    cached: watch::Sender<u64>,
    /// The CPU time the command used since it started, where that reads.
    cpu_time: watch::Sender<Option<Duration>>,
    peaks: Arc<ReadPeaks>,
    /// How the command's scope carried out each pause.
    reports: watch::Sender<Option<PauseReport>>,
    /// Counts each pause, thaw and reconnect, which outdate the reclaims
    /// of the pauses before them.
    pauses: Arc<AtomicU64>,
    /// Why protection stopped the command, once it did.
    stopped: watch::Sender<Option<String>>,
    /// The pause higher-ranked work asked for, while the command is paused.
    paused: watch::Sender<Option<PauseRequest>>,
    /// Higher-ranked work paused the command at some point of its run.
    was_paused: AtomicBool,
    /// The command exited on its own, rather than the wrapper or the
    /// daemon ending it.
    exited: AtomicBool,
    /// The paused command was cancelled in the queue, so it runs no more.
    cancelled: AtomicBool,
    /// Takes the run's end to the daemon.
    ended: Mutex<Option<oneshot::Sender<RunReport>>>,
    /// Holds the admission until the run's end reached the daemon.
    holder: Mutex<Option<JoinHandle<()>>>,
    /// The execution the run registered, which the daemon scores its
    /// processes by and which asks for the admission again as the running
    /// command's.
    execution: watch::Sender<Option<ExecutionId>>,
    /// The daemon verified that no process of the run survives it.
    left_nothing: AtomicBool,
    jobs: Option<Jobs>,
    tools: Vec<BuildToolName>,
    jobs_at_start: Option<u32>,
    cpu_quota: bool,
}

/// What a command protection stopped does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AfterStop {
    RunsAgain,
    /// A process of its run may survive, which a run beside it could
    /// clash with, such as over a build's outputs.
    LeftProcesses,
}

impl AfterStop {
    /// What follows the stop of a run that `left_nothing`.
    pub(super) fn after(left_nothing: bool) -> Self {
        match left_nothing {
            true => Self::RunsAgain,
            false => Self::LeftProcesses,
        }
    }
}

impl Admission {
    /// Wait until the daemon admits `run` in `space`, asked for `admit_as`,
    /// telling the user what holds it back meanwhile.
    pub(super) async fn wait(
        paths: &CommandPaths,
        space: &SpaceSelector,
        run: &CommandRun,
        admit_as: AdmitAs,
    ) -> Result<Self> {
        // `--now` starts the first run alone: a run protection stopped
        // waits for healthy readings however it was started.
        let now = run.now && !matches!(admit_as, AdmitAs::AfterStop { .. });
        let request = Request {
            paths,
            space,
            run,
            now,
            admit_as,
        };
        // Listen before the request reaches the daemon: a signal that comes
        // before a listener subscribes is lost, since an earlier run of the
        // command took over the signals' default action.
        let mut interrupts = Interrupts::listen();
        let (link, admitted) = tokio::select! {
            admitted = request.admitted() => admitted?,
            signal = interrupts.received() => bail!("{signal} while {} waited for memory", run.key),
        };
        let (using, using_now) = watch::channel(0);
        let (swapped, swapped_now) = watch::channel(0);
        let (cached, cached_now) = watch::channel(0);
        let (cpu_time, cpu_time_now) = watch::channel(None);
        let (reports, reported) = watch::channel(None);
        let (stopped, _) = watch::channel(None);
        let (ended, end) = oneshot::channel();
        let shared = Arc::new(Shared {
            using,
            swapped,
            cached,
            cpu_time,
            peaks: Arc::default(),
            reports,
            pauses: Arc::new(AtomicU64::new(0)),
            stopped,
            paused: watch::channel(None).0,
            was_paused: AtomicBool::new(false),
            exited: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            ended: Mutex::new(Some(ended)),
            holder: Mutex::new(None),
            execution: watch::channel(None).0,
            left_nothing: AtomicBool::new(false),
            jobs: admitted.jobserver.then(Jobs::create).transpose()?,
            tools: admitted.tools,
            jobs_at_start: admitted.jobs_at_start,
            cpu_quota: admitted.cpu_quota,
        });
        let holding = Holding {
            paths: paths.clone(),
            space: space.clone(),
            key: run.key.clone(),
            configured: run.configured.clone(),
            shared: Arc::downgrade(&shared),
        };
        let registered = shared.execution.subscribe();
        let reads = Reads {
            using: using_now,
            swapped: swapped_now,
            cached: cached_now,
            cpu_time: cpu_time_now,
            peaks: shared.peaks.clone(),
            reported,
            registered,
            tokens: shared.jobs.as_ref().map(Jobs::tokens),
        };
        let holder = tokio::spawn(holding.hold(link, reads, end));
        *shared.holder.lock().unwrap() = Some(holder);
        Ok(Self(shared))
    }

    /// The execution the run registered, once it did.
    pub(super) fn execution(&self) -> Option<ExecutionId> {
        self.0.execution.borrow().clone()
    }

    /// The run registered as `execution`.
    pub(super) fn runs_as(&self, execution: &ExecutionId) {
        self.0.execution.send_replace(Some(execution.clone()));
    }

    pub(super) fn jobs(&self) -> Option<&Jobs> {
        self.0.jobs.as_ref()
    }

    pub(super) fn tools(&self) -> &[BuildToolName] {
        &self.0.tools
    }

    /// The jobs its build tools run, which the daemon granted as it
    /// started; none where it granted none.
    pub(super) fn jobs_at_start(&self) -> Option<u32> {
        self.0.jobs_at_start
    }

    /// The cores of CPU time its scope takes, one for each job granted at
    /// its start, where a CPU quota takes its concurrency.
    pub(super) fn cpu_quota(&self) -> Option<u32> {
        self.jobs_at_start().filter(|_| self.0.cpu_quota)
    }

    /// What its reads record as its concurrency.
    pub(super) fn concurrent(&self) -> Concurrent {
        Concurrent::new(self.jobs().cloned(), self.jobs_at_start())
    }

    /// Where the run's memory reads report what it holds now.
    pub(super) fn usage(&self) -> watch::Sender<u64> {
        self.0.using.clone()
    }

    /// Where the run's reads report the CPU time it used since it started.
    pub(super) fn read_reports(&self) -> ReadReports {
        ReadReports {
            cpu_time: self.0.cpu_time.clone(),
            peaks: self.0.peaks.clone(),
        }
    }

    /// Where the reads of a run in no scope report what of its usage they
    /// cannot show in RAM, which a scope's reads report as its swap.
    pub(super) fn swap_usage(&self) -> watch::Sender<u64> {
        self.0.swapped.clone()
    }

    /// What tells the run's supervision that protection stopped it.
    pub(super) fn stops(&self) -> watch::Receiver<Option<String>> {
        self.0.stopped.subscribe()
    }

    /// Why protection stopped the command, if it did.
    pub(super) fn stopped(&self) -> Option<String> {
        self.0.stopped.borrow().clone()
    }

    /// What the run's scope reads to pause and resume the command.
    /// A pause that came before is applied at once.
    pub(super) fn pausing(&self) -> Pausing {
        let mut paused = self.0.paused.subscribe();
        if paused.borrow().is_some() {
            paused.mark_changed();
        }
        Pausing {
            paused,
            using: self.0.using.clone(),
            swapped: self.0.swapped.clone(),
            cached: self.0.cached.clone(),
            reports: self.0.reports.clone(),
            pauses: self.0.pauses.clone(),
            stops: false,
        }
    }

    /// Whether higher-ranked work paused the command during its run, and
    /// it then exited on its own, as a failure after the pause would.
    pub(super) fn exited_after_pause(&self) -> bool {
        self.0.was_paused.load(Ordering::Relaxed) && self.0.exited.load(Ordering::Relaxed)
    }

    /// Whether the paused command was cancelled in the queue.
    pub(super) fn cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Relaxed)
    }

    /// The command exited on its own, not interrupted or stopped.
    pub(super) fn exited(&self) {
        self.0.exited.store(true, Ordering::Relaxed);
    }

    /// The daemon answered the run's end: it verified that no process of
    /// the run survives, or not.
    pub(super) fn completed(&self, left_nothing: bool) {
        self.0.left_nothing.store(left_nothing, Ordering::Relaxed);
    }

    /// Whether the daemon verified that no process of the run survives.
    pub(super) fn left_nothing(&self) -> bool {
        self.0.left_nothing.load(Ordering::Relaxed)
    }

    /// Report the run's end, `ran`, and give up its admission once the
    /// daemon has it.
    pub(super) async fn end(&self, ran: RunReport) {
        let ended = self.0.ended.lock().unwrap().take();
        if let Some(ended) = ended {
            let _ = ended.send(ran);
        }
        let holder = self.0.holder.lock().unwrap().take();
        if let Some(holder) = holder {
            let _ = holder.await;
        }
    }
}

/// Why a run that ended with `code` counts as stopped, if it does:
/// protection `stopped` it, or it failed as it `exited_after_pause` on its
/// own, as a command whose clocks ran on while it was frozen may. An
/// interrupt or a stop of the user's is no such failure.
pub(super) fn stop_reason(
    stopped: Option<String>,
    exited_after_pause: bool,
    code: i32,
) -> Option<String> {
    let failed_after_pause = code != 0 && exited_after_pause;
    stopped.or_else(|| failed_after_pause.then(|| "a failure after a pause".into()))
}

/// A pause higher-ranked work asked for: why, and which pause it is. A
/// thaw, a later pause or a reconnect outdates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PauseRequest {
    pub(super) reason: String,
    pub(super) pause: u64,
}

/// Whether a reconnect outdated the pause `asked` for, which the pause the
/// run is in now, `pause`, tells: the new daemon admitted the command as
/// running.
fn outdated(asked: Option<&PauseRequest>, pause: u64) -> bool {
    asked.is_some_and(|asked| asked.pause != pause)
}

/// What a run's scope reads to pause its command for higher-ranked work and
/// resume it.
#[derive(Clone)]
pub(super) struct Pausing {
    paused: watch::Receiver<Option<PauseRequest>>,
    using: watch::Sender<u64>,
    swapped: watch::Sender<u64>,
    cached: watch::Sender<u64>,
    reports: watch::Sender<Option<PauseReport>>,
    pauses: Arc<AtomicU64>,
    /// Whether every pause stops the command instead.
    stops: bool,
}

impl Pausing {
    /// One that nothing asks to pause, whose reports go nowhere, for a
    /// test that drives the pauses itself.
    #[cfg(test)]
    pub(super) fn unheard() -> Self {
        Self {
            paused: watch::channel(None).1,
            using: watch::channel(0).0,
            swapped: watch::channel(0).0,
            cached: watch::channel(0).0,
            reports: watch::channel(None).0,
            pauses: Arc::new(AtomicU64::new(0)),
            stops: false,
        }
    }

    /// It stopping the command at every pause where `stops`.
    pub(super) fn stopping_only(self, stops: bool) -> Self {
        Self { stops, ..self }
    }

    /// Whether every pause stops the command instead, as for one in a
    /// terminal's foreground.
    pub(super) fn stops(&self) -> bool {
        self.stops
    }

    /// Resolves with the pause once the command is to pause, or with none
    /// once it is to resume; never once the run's admission is gone. It
    /// passes over a pause a reconnect outdated, whose thaw follows.
    pub(super) async fn changed(&mut self) -> Option<PauseRequest> {
        loop {
            if self.paused.changed().await.is_err() {
                return std::future::pending().await;
            }
            let asked = self.paused.borrow_and_update().clone();
            if !outdated(asked.as_ref(), self.pause()) {
                return asked;
            }
        }
    }

    /// Have the holder stop the command where it cannot carry out the
    /// pause `asked` for, as protection stops it, unless a reconnect
    /// outdated that pause, with what the pause `freed` where it was
    /// measured.
    pub(super) fn stop_instead(&self, asked: PauseRequest, freed: Option<Freed>) {
        let PauseRequest { reason, pause } = asked;
        let outcome = PauseOutcome::Stops { reason };
        self.reports.send_replace(Some(PauseReport {
            pause,
            outcome,
            freed,
        }));
    }

    /// Report that the paused command holds `bytes` in swap.
    pub(super) fn swapped(&self, bytes: u64) {
        self.swapped.send_replace(bytes);
    }

    /// Report that `bytes` of what the command holds are active page cache.
    pub(super) fn cached(&self, bytes: u64) {
        self.cached.send_replace(bytes);
    }

    /// The pause the command is in now, which a reclaim serves.
    pub(super) fn pause(&self) -> u64 {
        self.pauses.load(Ordering::SeqCst)
    }

    /// Report that the reclaim of `pause` pushed the command's memory to
    /// swap, which `freed`, leaving it `memory` bytes in RAM and `swapped`
    /// in swap. The readings change first, so no usage report after the
    /// reclaim's carries older ones.
    pub(super) fn reclaimed(&self, freed: Freed, (memory, swapped): (u64, u64), pause: u64) {
        self.using.send_replace(memory);
        self.swapped.send_replace(swapped);
        let outcome = PauseOutcome::Reclaimed { memory, swapped };
        self.reports.send_replace(Some(PauseReport {
            pause,
            outcome,
            freed: Some(freed),
        }));
    }
}

/// What a pause freed: `freed` of the `held` bytes the command held in RAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Freed {
    held: u64,
    freed: u64,
}

impl Freed {
    /// What a pause freed of the `held` bytes, which leaves `resident` in
    /// RAM.
    pub(super) fn of(held: u64, resident: u64) -> Self {
        Self {
            held,
            freed: held.saturating_sub(resident),
        }
    }

    /// Whether the pause freed enough to stand: at least half of what the
    /// command held. Locked pages or full swap leave less.
    pub(super) fn is_enough(self) -> bool {
        self.held.saturating_sub(self.freed) <= self.held / 2
    }
}

/// How the scope carried out a pause, which pause it served, and what the
/// pause freed where that was measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PauseReport {
    pause: u64,
    outcome: PauseOutcome,
    freed: Option<Freed>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PauseOutcome {
    /// The reclaim left the command `memory` bytes in RAM and `swapped` in
    /// swap.
    Reclaimed { memory: u64, swapped: u64 },
    /// The pause freed too little, or none could start, so the command
    /// stops for `reason`.
    Stops { reason: String },
}

/// What the holder does with `report`, while the run is in the pause
/// `current`: nothing for a pause a thaw, a later pause or a reconnect
/// outdated. The holder reads it in the task that takes reconnects, so
/// none outdates the pause between this check and what follows.
fn current_report(report: Option<PauseReport>, current: Option<u64>) -> Option<PauseReport> {
    report.filter(|report| Some(report.pause) == current)
}

/// What a run's holder reports to the daemon or acts on as it changes:
/// what the run holds and swapped out, how its scope carried out each
/// pause, and the execution it registered.
struct Reads {
    using: watch::Receiver<u64>,
    swapped: watch::Receiver<u64>,
    cached: watch::Receiver<u64>,
    cpu_time: watch::Receiver<Option<Duration>>,
    peaks: Arc<ReadPeaks>,
    reported: watch::Receiver<Option<PauseReport>>,
    registered: watch::Receiver<Option<ExecutionId>>,
    tokens: Option<watch::Receiver<Tokens>>,
}

async fn tokens_changed(tokens: &mut Option<watch::Receiver<Tokens>>) -> Tokens {
    let Some(tokens) = tokens else {
        return std::future::pending().await;
    };
    match tokens.changed().await {
        Ok(()) => *tokens.borrow_and_update(),
        Err(_) => std::future::pending().await,
    }
}

/// The signals that end a waiting command: the user interrupts the wrapper
/// or its session ends. Once a run of the command has listened for these,
/// they no longer end the wrapper on their own.
struct Interrupts {
    interrupt: Option<Signal>,
    terminate: Option<Signal>,
    hangup: Option<Signal>,
}

impl Interrupts {
    /// Listen for each signal the wrapper can listen for.
    fn listen() -> Self {
        let listen = |kind| signal::unix::signal(kind).ok();
        Self {
            interrupt: listen(SignalKind::interrupt()),
            terminate: listen(SignalKind::terminate()),
            hangup: listen(SignalKind::hangup()),
        }
    }

    /// Resolves with the name of the first signal received since
    /// [`Self::listen`].
    async fn received(&mut self) -> &'static str {
        tokio::select! {
            () = received(&mut self.interrupt) => "interrupted",
            () = received(&mut self.terminate) => "terminated",
            () = received(&mut self.hangup) => "hung up",
        }
    }
}

/// Resolves once `listener` receives its signal, never without a listener.
async fn received(listener: &mut Option<Signal>) {
    match listener {
        Some(listener) => drop(listener.recv().await),
        None => std::future::pending().await,
    }
}

/// A waiting command's request for admission: its daemon, space and
/// command, whether it runs at once, and what it asks to be admitted as.
struct Request<'a> {
    paths: &'a CommandPaths,
    space: &'a SpaceSelector,
    run: &'a CommandRun,
    now: bool,
    admit_as: AdmitAs,
}

impl Request<'_> {
    /// The link on which the daemon admitted the command, and how it runs
    /// the command's jobs. A daemon that
    /// hangs up first, as a restart does, is asked again, and the command
    /// waits behind the work queued since. Only a daemon that keeps hanging
    /// up before it says what holds the command back is asked ever later.
    async fn admitted(&self) -> Result<(CommandAdmission, AdmittedJobs)> {
        let mut delays = Delays::new(retries());
        loop {
            let mut link = self.send().await?;
            match admitted(&mut link, Some(&self.run.key)).await? {
                Waited::HungUp { waited } => {
                    if waited {
                        delays.reset();
                    }
                    eprintln!(
                        "shoal: the daemon hung up while {} waited; asking again",
                        self.run.key
                    );
                    tokio::time::sleep(delays.take()).await;
                }
                waited => return Ok((link, waited.admission()?)),
            }
        }
    }

    async fn send(&self) -> Result<CommandAdmission> {
        let (space, key) = (self.space.clone(), self.run.key.clone());
        let configured = self.run.configured.clone();
        let admit_as = self.admit_as.clone();
        CommandAdmission::request(self.paths, space, key, configured, self.now, admit_as).await
    }
}

/// How the daemon admitted a command to run its jobs: under a jobserver of
/// its own, with the jobs its build tools take at its start, both or
/// neither.
struct AdmittedJobs {
    jobserver: bool,
    tools: Vec<BuildToolName>,
    jobs_at_start: Option<u32>,
    cpu_quota: bool,
}

/// How a wait for admission ended.
enum Waited {
    Admitted(AdmittedJobs),
    /// Protection stopped the waiting command, for this reason.
    Stopped(String),
    /// The daemon closed the link, as a restart does, after it told the
    /// command what holds it back, or at once.
    HungUp {
        waited: bool,
    },
}

impl Waited {
    /// How the admission it gave runs the command's jobs, or why there was
    /// none.
    fn admission(self) -> Result<AdmittedJobs> {
        match self {
            Self::Admitted(jobs) => Ok(jobs),
            Self::Stopped(reason) => bail!("{reason}"),
            Self::HungUp { .. } => bail!("the daemon hung up before it admitted the command"),
        }
    }
}

/// Wait for the daemon to admit the command on `link`, telling the user
/// what holds `key` back meanwhile, or quietly without a key.
async fn admitted(link: &mut CommandAdmission, key: Option<&CommandKey>) -> Result<Waited> {
    let mut waited = false;
    loop {
        let frame = match link.frame().await {
            Ok(frame) => frame,
            Err(error) if stream_closed(&error) => return Ok(Waited::HungUp { waited }),
            Err(error) => return Err(error),
        };
        match frame {
            AdmissionFrame::Admitted {
                jobserver,
                tools,
                jobs_at_start,
                cpu_quota,
            } => {
                let jobs = AdmittedJobs {
                    jobserver,
                    tools,
                    jobs_at_start,
                    cpu_quota,
                };
                return Ok(Waited::Admitted(jobs));
            }
            AdmissionFrame::Waiting {
                held: Some(held),
                estimate,
            } => {
                waited = true;
                if let Some(key) = key {
                    let held = command_held_label(&held, estimate.as_ref());
                    eprintln!("shoal: {key} waits for {held}");
                }
            }
            // Only an admitted run pauses.
            AdmissionFrame::Waiting { held: None, .. }
            | AdmissionFrame::Recorded
            | AdmissionFrame::Pause { .. }
            | AdmissionFrame::Resume
            | AdmissionFrame::Grant { .. }
            | AdmissionFrame::Cancel { .. } => {}
            AdmissionFrame::Stop { reason } => return Ok(Waited::Stopped(reason)),
        }
    }
}

/// Whether the daemon on `link` says it recorded the run's end before it
/// hangs up.
async fn recorded(link: &mut CommandAdmission) -> bool {
    loop {
        match link.frame().await {
            Ok(AdmissionFrame::Recorded) => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

/// What asking for a lost admission again came to.
enum Again {
    /// The admission of the running command.
    Held(CommandAdmission),
    /// The run ended meanwhile, with its end to report.
    Ended(RunReport),
    /// The run ended without a report.
    Gone,
}

/// What holds a run's admission: its daemon, space and command, and the
/// run's shared state while the run lasts.
struct Holding {
    paths: CommandPaths,
    space: SpaceSelector,
    key: CommandKey,
    configured: Option<Configured>,
    shared: std::sync::Weak<Shared>,
}

impl Holding {
    /// Hold the run's admission on `link`: relay protection's stop and
    /// higher-ranked work's pauses, report what the run holds, from
    /// `reads`, while it changes, and its end once `end` gives it. A link
    /// the daemon dropped, as a restart does, is asked for again as the
    /// running command's.
    async fn hold(
        self,
        mut link: CommandAdmission,
        mut reads: Reads,
        mut end: oneshot::Receiver<RunReport>,
    ) {
        let mut tick = tokio::time::interval(USING_INTERVAL);
        loop {
            tokio::select! {
                ran = &mut end => {
                    if let Ok(ran) = ran {
                        self.deliver(Some(link), ran).await;
                    }
                    return;
                }
                frame = link.frame() => match frame {
                    Ok(AdmissionFrame::Stop { reason }) => self.stop(reason),
                    Ok(AdmissionFrame::Pause { reason }) => self.pause(Some(reason)),
                    Ok(AdmissionFrame::Resume) => self.pause(None),
                    Ok(AdmissionFrame::Cancel { reason }) => self.cancel(reason),
                    Ok(AdmissionFrame::Grant { tokens }) => self.grant(tokens),
                    Ok(_) => {}
                    Err(_) => match self.again(&mut end).await {
                        Again::Held(again) => {
                            link = again;
                            self.outdate_pauses();
                            self.resume_lost_pause();
                            // The new daemon learns what the run holds.
                            if let Some(tokens) = reads.tokens.as_mut() {
                                tokens.mark_changed();
                            }
                        }
                        Again::Ended(ran) => {
                            self.deliver(None, ran).await;
                            return;
                        }
                        Again::Gone => return,
                    },
                },
                _ = tick.tick() => {
                    let changed = |read: &watch::Receiver<u64>| read.has_changed().unwrap_or(false);
                    let memory_changed = [&reads.using, &reads.swapped, &reads.cached].into_iter().any(changed);
                    if memory_changed || reads.cpu_time.has_changed().unwrap_or(false) {
                        let memory = *reads.using.borrow_and_update();
                        let swapped = *reads.swapped.borrow_and_update();
                        let cached = *reads.cached.borrow_and_update();
                        let cpu_time = *reads.cpu_time.borrow_and_update();
                        let (peak, jobs) = reads.peaks.take();
                        let report = RunReport::Using {
                            memory: ByteCount(memory),
                            swapped: ByteCount(swapped),
                            cached: ByteCount(cached),
                            cpu_ms: cpu_time.map(|cpu| u64::try_from(cpu.as_millis()).unwrap_or(u64::MAX)),
                            peak: ByteCount(peak),
                            jobs,
                        };
                        let _ = link.report(report).await;
                    }
                }
                Ok(()) = reads.reported.changed() => {
                    let report = reads.reported.borrow_and_update().clone();
                    if let Some(report) = current_report(report, self.current_pause()) {
                        if let Some(Freed { held, freed }) = report.freed {
                            let freed = RunReport::PauseFreed { held: ByteCount(held), freed: ByteCount(freed) };
                            let _ = link.report(freed).await;
                        }
                        match report.outcome {
                            PauseOutcome::Reclaimed { memory, swapped } => {
                                let reclaimed = RunReport::Reclaimed {
                                    memory: ByteCount(memory),
                                    swapped: ByteCount(swapped),
                                };
                                let _ = link.report(reclaimed).await;
                            }
                            PauseOutcome::Stops { reason } => self.stop(reason),
                        }
                    }
                }
                tokens = tokens_changed(&mut reads.tokens) => {
                    let _ = link.report(RunReport::Tokens(tokens)).await;
                }
                Ok(()) = reads.registered.changed() => {
                    let execution = reads.registered.borrow_and_update().clone();
                    if let Some(execution) = execution {
                        let _ = link.report(RunReport::Registered { execution }).await;
                    }
                }
            }
        }
    }

    /// Tell the run that protection stopped it for `reason`. A paused
    /// command thaws first, so it can take the stop's signal.
    fn stop(&self, reason: String) {
        if let Some(shared) = self.shared.upgrade() {
            shared.paused.send_replace(None);
            shared.stopped.send_replace(Some(reason));
        }
    }

    /// The pause the run is in now; none once it ended.
    fn current_pause(&self) -> Option<u64> {
        let shared = self.shared.upgrade()?;
        Some(shared.pauses.load(Ordering::SeqCst))
    }

    /// Outdate the reclaims of every pause before now, as a reconnect does:
    /// the new daemon knows none of them.
    fn outdate_pauses(&self) {
        if let Some(shared) = self.shared.upgrade() {
            shared.pauses.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn grant(&self, tokens: u32) {
        if let Some(jobs) = self
            .shared
            .upgrade()
            .as_ref()
            .and_then(|shared| shared.jobs.as_ref())
        {
            jobs.grant(tokens);
        }
    }

    /// Stop the paused run for good, as the queue cancelled it for
    /// `reason`.
    fn cancel(&self, reason: String) {
        if let Some(shared) = self.shared.upgrade() {
            shared.cancelled.store(true, Ordering::Relaxed);
        }
        self.stop(reason);
    }

    /// Resume a paused run whose admission a daemon lost, as a restart does:
    /// the new daemon admitted it as running, and pauses it again should
    /// higher-ranked work still need its memory.
    fn resume_lost_pause(&self) {
        let paused = (self.shared.upgrade()).is_some_and(|shared| shared.paused.borrow().is_some());
        if paused {
            self.pause(None);
        }
    }

    /// Tell the run that higher-ranked work paused it for `reason`, or
    /// resumes it without one, and the user too.
    fn pause(&self, reason: Option<String>) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let pause = shared.pauses.fetch_add(1, Ordering::SeqCst) + 1;
        match &reason {
            Some(reason) => {
                shared.was_paused.store(true, Ordering::Relaxed);
                eprintln!(
                    "shoal: {} paused for {reason}; resumes once it fits",
                    self.key
                );
            }
            None => eprintln!("shoal: {} resumed", self.key),
        }
        shared
            .paused
            .send_replace(reason.map(|reason| PauseRequest { reason, pause }));
    }

    /// The admission of the running command again, from a daemon that lost
    /// it, or the run's end, which `end` says, should the run end meanwhile.
    async fn again(&self, end: &mut oneshot::Receiver<RunReport>) -> Again {
        tokio::select! {
            link = self.reconnect() => Again::Held(link),
            ran = &mut *end => ran.map_or(Again::Gone, Again::Ended),
        }
    }

    /// Report the run's end, `ran`, on `link` until the daemon says it
    /// recorded it. When the daemon does not, or there is no link, report it
    /// again on the admission asked for again, for as long as the run's
    /// completion waits for a restarting daemon.
    async fn deliver(&self, mut link: Option<CommandAdmission>, ran: RunReport) {
        let attempt = || {
            let (link, ran) = (link.take(), ran.clone());
            async move {
                let mut current = match link {
                    Some(link) => link,
                    None => self.reconnect().await,
                };
                let delivered = current.report(ran).await.is_ok() && recorded(&mut current).await;
                delivered.then_some(()).ok_or(())
            }
        };
        let delivered = shoal_retry::until_ok(retries(), attempt);
        let _ = tokio::time::timeout(timing::REATTACH_EXIT_TIMEOUT, delivered).await;
    }

    /// Ask for the admission again, as the running command's, until a
    /// daemon gives it. Each failure, such as a daemon still restarting or
    /// a scope not yet reattached, is tried again after a longer wait.
    async fn reconnect(&self) -> CommandAdmission {
        let attempt = || async {
            let mut link = self.request_again().await?;
            admitted(&mut link, None).await?.admission()?;
            anyhow::Ok(link)
        };
        shoal_retry::until_ok(retries(), attempt).await
    }

    /// Ask for the running command's admission again, as its execution's.
    async fn request_again(&self) -> Result<CommandAdmission> {
        let execution = self.registered().await?;
        let shared = self.shared.upgrade().context("the run ended")?;
        let admit_as = AdmitAs::Running {
            execution,
            jobs_at_start: shared.jobs_at_start,
        };
        let request = CommandAdmission::request(
            &self.paths,
            self.space.clone(),
            self.key.clone(),
            self.configured.clone(),
            false,
            admit_as,
        );
        request.await
    }

    /// The execution the run registered, once it does. The command starts
    /// only after its execution registered, so nothing runs while this
    /// waits, and the daemon checks the renewal against that execution.
    async fn registered(&self) -> Result<ExecutionId> {
        let mut registered = (self.shared.upgrade())
            .context("the run ended")?
            .execution
            .subscribe();
        let execution = registered.wait_for(Option::is_some).await;
        let execution = execution.ok().and_then(|execution| execution.clone());
        execution.context("the run ended before it registered")
    }
}

/// What the wrapper says as protection's stop of `key`, for `reason`,
/// ends its run, which does `next`.
pub(super) fn stopped_message(key: &CommandKey, reason: &str, next: AfterStop) -> String {
    let at = UnixTime::now().local_minutes();
    let stopped = format!("shoal: {key} stopped for {reason} at {at}");
    match next {
        AfterStop::RunsAgain => format!("{stopped}; runs again once it fits"),
        AfterStop::LeftProcesses => {
            format!("{stopped}; not running again beside processes it may have left")
        }
    }
}

#[cfg(test)]
mod tests;
