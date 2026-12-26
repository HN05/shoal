use std::{
    ffi::OsString,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::{Context as _, Result, bail, ensure};
use backon::ExponentialBuilder;
use shoal_core::process::control_group::CpuTime;
use shoal_ids::run_ids::RunId;
use shoal_ids::space_ids::SpaceNumber;
use shoal_ids::{cache_claim_ids::CacheClaimId, execution_ids::ExecutionId};
use shoal_protocol::{
    agent_ends::EndCause,
    byte_counts::ByteCount,
    runs::{
        AdmissionFrame, AdmitAs, BuildToolName, CommandKey, Configured, RamFreed, RunReport, Tokens,
    },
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

use super::Ran;
use super::curve_reads::{ReadPeaks, ReadReports, SharedRecording};
use super::jobs::{Concurrent, Jobs};
use super::pause_progress::{Freed, Settled};

const USING_INTERVAL: Duration = Duration::from_secs(5);

/// The retry delays are spread, so the wrappers of a restarted daemon do not
/// all ask at once.
fn retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(30))
        .with_jitter()
}

#[derive(Debug, Clone)]
pub struct CommandRun {
    pub directory: Option<std::path::PathBuf>,
    pub key: CommandKey,
    pub configured: Option<Configured>,
    pub now: bool,
}

#[derive(Clone)]
pub(super) struct Admission(Arc<Shared>);

struct Shared {
    using: watch::Sender<u64>,
    /// `using` leaves it out.
    swapped: watch::Sender<u64>,
    /// Active page cache outlasts the command.
    cached: watch::Sender<u64>,
    cpu_time: watch::Sender<Option<CpuTime>>,
    peaks: Arc<ReadPeaks>,
    recording: SharedRecording,
    reports: watch::Sender<Option<PauseReport>>,
    /// The latest pause that ended before its memory was gone.
    cut_short: watch::Sender<Option<Freed>>,
    /// Each pause, thaw and reconnect outdates the reclaims of the pauses
    /// before them.
    pauses: Arc<AtomicU64>,
    stopped: watch::Sender<Option<String>>,
    paused: watch::Sender<Option<PauseRequest>>,
    was_paused: AtomicBool,
    /// The command exited on its own, rather than the wrapper or the daemon
    /// ending it.
    exited: AtomicBool,
    cancelled: AtomicBool,
    ended: Mutex<Option<oneshot::Sender<RunReport>>>,
    /// Holds the admission until the run's end reached the daemon.
    holder: Mutex<Option<JoinHandle<()>>>,
    /// The daemon scores its processes by it, and it asks for the admission
    /// again as the running command's.
    execution: watch::Sender<Option<ExecutionId>>,
    left_nothing: AtomicBool,
    jobs: Option<Jobs>,
    tools: Vec<BuildToolName>,
    jobs_at_start: Option<u32>,
    cpu_quota: bool,
    cache_claim: Option<CacheClaimId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AfterStop {
    RunsAgain,
    /// A run beside it could clash with a survivor, such as over a build's
    /// outputs.
    LeftProcesses,
}

impl AfterStop {
    pub(super) fn after(left_nothing: bool) -> Self {
        match left_nothing {
            true => Self::RunsAgain,
            false => Self::LeftProcesses,
        }
    }
}

/// How a command's wait for admission ended.
pub(super) enum Wait {
    Admitted(Admission),
    Ended(Ended),
}

/// A waiting command that a stop of its space ended, as before a shutdown.
pub(super) struct Ended {
    link: CommandAdmission,
    cause: EndCause,
    space: SpaceNumber,
}

impl Ended {
    /// Have the daemon keep `command` for `shoal resume`, as a command
    /// that ran keeps itself once its stop ends it, and end the `handed`
    /// run that runs it, then exit as such a command does. Unless the
    /// daemon kept it, the runner reports the run's end itself.
    pub(super) async fn keep(mut self, command: &[OsString], handed: Option<RunId>) -> Ran {
        let code = shoal_protocol::runs::ENDED_BY_STOP;
        match self.kept(command, handed).await {
            Ok(()) => {
                eprintln!("{}", super::pause::kept_command(&self.cause, self.space));
                Ran::Kept(code)
            }
            Err(error) => {
                eprintln!("warning: cannot record stopped command: {error:#}");
                Ran::Exited(code)
            }
        }
    }

    async fn kept(&mut self, command: &[OsString], run: Option<RunId>) -> Result<()> {
        // A lossy record would report a different command than the one stopped.
        let argv = (command.iter())
            .map(|arg| arg.to_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .context("an argument is not valid UTF-8")?;
        self.link.report(RunReport::Stopped { argv, run }).await?;
        ensure!(
            recorded(&mut self.link).await,
            "the daemon hung up before it kept the command"
        );
        Ok(())
    }
}

impl Admission {
    pub(super) async fn wait(
        paths: &CommandPaths,
        space: &SpaceSelector,
        run: &CommandRun,
        (admit_as, arrived_at): (AdmitAs, UnixTime),
    ) -> Result<Wait> {
        // `--now` starts the first run alone: a run protection stopped
        // waits for healthy readings however it was started.
        let now = run.now && !matches!(admit_as, AdmitAs::AfterStop { .. });
        let first_run = admit_as.first_run().cloned();
        let request = Request {
            paths,
            space,
            run,
            now,
            admit_as,
            arrived_at,
        };
        // Listen before the request reaches the daemon: a signal that comes
        // before a listener subscribes is lost, since an earlier run of the
        // command took over the signals' default action.
        let mut interrupts = Interrupts::listen();
        let (link, waited) = tokio::select! {
            admitted = request.admitted() => admitted?,
            signal = interrupts.received() => bail!("{signal} while {} waited for memory", run.key),
        };
        let admitted = match waited {
            Waited::Ended { cause, space } => return Ok(Wait::Ended(Ended { link, cause, space })),
            waited => waited.admission()?,
        };
        let (using, using_now) = watch::channel(0);
        let (swapped, swapped_now) = watch::channel(0);
        let (cached, cached_now) = watch::channel(0);
        let (cpu_time, cpu_time_now) = watch::channel(None);
        let (reports, reported) = watch::channel(None);
        let (cut_short, cut) = watch::channel(None);
        let (stopped, _) = watch::channel(None);
        let (ended, end) = oneshot::channel();
        let shared = Arc::new(Shared {
            using,
            swapped,
            cached,
            cpu_time,
            peaks: Arc::default(),
            recording: SharedRecording::default(),
            reports,
            cut_short,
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
            cache_claim: admitted.cache_claim,
        });
        let holding = Holding {
            paths: paths.clone(),
            space: space.clone(),
            key: run.key.clone(),
            configured: run.configured.clone(),
            shared: Arc::downgrade(&shared),
            first_run,
            arrived_at,
        };
        let registered = shared.execution.subscribe();
        let reads = Reads {
            using: using_now,
            swapped: swapped_now,
            cached: cached_now,
            cpu_time: cpu_time_now,
            peaks: shared.peaks.clone(),
            reported,
            cut,
            registered,
            tokens: shared.jobs.as_ref().map(Jobs::tokens),
        };
        let holder = tokio::spawn(holding.hold(link, reads, end));
        *shared.holder.lock().unwrap() = Some(holder);
        Ok(Wait::Admitted(Self(shared)))
    }

    pub(super) fn execution(&self) -> Option<ExecutionId> {
        self.0.execution.borrow().clone()
    }

    pub(super) fn runs_as(&self, execution: &ExecutionId) {
        self.0.execution.send_replace(Some(execution.clone()));
    }

    pub(super) fn jobs(&self) -> Option<&Jobs> {
        self.0.jobs.as_ref()
    }

    pub(super) fn tools(&self) -> &[BuildToolName] {
        &self.0.tools
    }

    /// None where the daemon granted none.
    pub(super) fn jobs_at_start(&self) -> Option<u32> {
        self.0.jobs_at_start
    }

    /// The CPU quota takes one core for each job granted at the run's start.
    pub(super) fn cpu_quota(&self) -> Option<u32> {
        self.jobs_at_start().filter(|_| self.0.cpu_quota)
    }

    pub(super) fn cache_claim(&self) -> Option<CacheClaimId> {
        self.0.cache_claim.clone()
    }

    pub(super) fn concurrent(&self) -> Concurrent {
        Concurrent::new(self.jobs().cloned(), self.jobs_at_start())
    }

    pub(super) fn usage(&self) -> watch::Sender<u64> {
        self.0.using.clone()
    }

    pub(super) fn read_reports(&self) -> ReadReports {
        ReadReports {
            cpu_time: self.0.cpu_time.clone(),
            peaks: self.0.peaks.clone(),
        }
    }

    pub(super) fn recording(&self) -> SharedRecording {
        self.0.recording.clone()
    }

    /// A scope's reads report it as its swap.
    pub(super) fn swap_usage(&self) -> watch::Sender<u64> {
        self.0.swapped.clone()
    }

    pub(super) fn stops(&self) -> watch::Receiver<Option<String>> {
        self.0.stopped.subscribe()
    }

    pub(super) fn stopped(&self) -> Option<String> {
        self.0.stopped.borrow().clone()
    }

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
            cut_short: self.0.cut_short.clone(),
            pauses: self.0.pauses.clone(),
            stops: false,
        }
    }

    /// Such an exit counts as a failure the pause caused.
    pub(super) fn exited_after_pause(&self) -> bool {
        self.0.was_paused.load(Ordering::Relaxed) && self.0.exited.load(Ordering::Relaxed)
    }

    pub(super) fn cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Relaxed)
    }

    pub(super) fn exited(&self) {
        self.0.exited.store(true, Ordering::Relaxed);
    }

    pub(super) fn completed(&self, left_nothing: bool) {
        self.0.left_nothing.store(left_nothing, Ordering::Relaxed);
    }

    pub(super) fn left_nothing(&self) -> bool {
        self.0.left_nothing.load(Ordering::Relaxed)
    }

    /// Gives up its admission once the daemon has the end.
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

/// A command whose clocks ran on while it was frozen may fail after a pause. An
/// interrupt or a stop of the user's is no such failure.
pub(super) fn stop_reason(
    stopped: Option<String>,
    exited_after_pause: bool,
    code: i32,
) -> Option<String> {
    let failed_after_pause = code != 0 && exited_after_pause;
    stopped.or_else(|| failed_after_pause.then(|| "a failure after a pause".into()))
}

/// A thaw, a later pause or a reconnect outdates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PauseRequest {
    pub(super) reason: String,
    pub(super) pause: u64,
}

/// The new daemon admitted the command as running.
fn outdated(asked: Option<&PauseRequest>, pause: u64) -> bool {
    asked.is_some_and(|asked| asked.pause != pause)
}

#[derive(Clone)]
pub(super) struct Pausing {
    paused: watch::Receiver<Option<PauseRequest>>,
    using: watch::Sender<u64>,
    swapped: watch::Sender<u64>,
    cached: watch::Sender<u64>,
    reports: watch::Sender<Option<PauseReport>>,
    cut_short: watch::Sender<Option<Freed>>,
    pauses: Arc<AtomicU64>,
    stops: bool,
}

impl Pausing {
    /// A pausing that nothing asks to pause, whose reports go nowhere, for a
    /// test that drives the pauses itself.
    #[cfg(test)]
    pub(super) fn unheard() -> Self {
        Self {
            paused: watch::channel(None).1,
            using: watch::channel(0).0,
            swapped: watch::channel(0).0,
            cached: watch::channel(0).0,
            reports: watch::channel(None).0,
            cut_short: watch::channel(None).0,
            pauses: Arc::new(AtomicU64::new(0)),
            stops: false,
        }
    }

    /// One that nothing asks to pause, whose pauses cut short `cut_short` hears.
    #[cfg(test)]
    pub(super) fn cutting(cut_short: watch::Sender<Option<Freed>>) -> Self {
        Self {
            cut_short,
            ..Self::unheard()
        }
    }

    pub(super) fn stopping_only(self, stops: bool) -> Self {
        Self { stops, ..self }
    }

    /// Every pause stops a command in a terminal's foreground instead.
    pub(super) fn stops(&self) -> bool {
        self.stops
    }

    /// Resolves with none once the command is to resume, and never once the
    /// run's admission is gone. It passes over a pause a reconnect outdated,
    /// whose thaw follows.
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

    /// Does nothing when a reconnect outdated that pause.
    pub(super) fn stop_instead(&self, asked: PauseRequest, freed: Option<Settled>) {
        let PauseRequest { reason, pause } = asked;
        let outcome = PauseOutcome::Stops { reason };
        self.reports.send_replace(Some(PauseReport {
            pause,
            outcome,
            freed,
        }));
    }

    /// Reports a pause that a stop or a resume ended before its memory was
    /// gone.
    pub(super) fn cut_short(&self, freed: Freed) {
        self.cut_short.send_replace(Some(freed));
    }

    pub(super) fn swapped(&self, bytes: u64) {
        self.swapped.send_replace(bytes);
    }

    pub(super) fn cached(&self, bytes: u64) {
        self.cached.send_replace(bytes);
    }

    pub(super) fn pause(&self) -> u64 {
        self.pauses.load(Ordering::SeqCst)
    }

    /// The readings change first, so no usage report after the reclaim's
    /// carries older ones.
    pub(super) fn reclaimed(&self, freed: Settled, (memory, swapped): (u64, u64), pause: u64) {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PauseReport {
    pause: u64,
    outcome: PauseOutcome,
    freed: Option<Settled>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PauseOutcome {
    Reclaimed { memory: u64, swapped: u64 },
    Stops { reason: String },
}

/// The report is dropped for a pause a thaw, a later pause or a reconnect
/// outdated. The holder reads it in the task that takes reconnects, so none
/// outdates the pause between this check and what follows.
fn current_report(report: Option<PauseReport>, current: Option<u64>) -> Option<PauseReport> {
    report.filter(|report| Some(report.pause) == current)
}

struct Reads {
    using: watch::Receiver<u64>,
    swapped: watch::Receiver<u64>,
    cached: watch::Receiver<u64>,
    cpu_time: watch::Receiver<Option<CpuTime>>,
    peaks: Arc<ReadPeaks>,
    reported: watch::Receiver<Option<PauseReport>>,
    cut: watch::Receiver<Option<Freed>>,
    registered: watch::Receiver<Option<ExecutionId>>,
    tokens: Option<watch::Receiver<Tokens>>,
}

fn ram_freed(freed: Freed) -> RamFreed {
    RamFreed {
        held: ByteCount(freed.held),
        swapped: ByteCount(freed.swapped),
        freed: ByteCount(freed.freed),
        took_ms: millis(freed.took),
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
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

/// Once a run of the command has listened for these signals, they no longer end
/// the wrapper on their own.
struct Interrupts {
    interrupt: Option<Signal>,
    terminate: Option<Signal>,
    hangup: Option<Signal>,
}

impl Interrupts {
    fn listen() -> Self {
        let listen = |kind| signal::unix::signal(kind).ok();
        Self {
            interrupt: listen(SignalKind::interrupt()),
            terminate: listen(SignalKind::terminate()),
            hangup: listen(SignalKind::hangup()),
        }
    }

    async fn received(&mut self) -> &'static str {
        tokio::select! {
            () = received(&mut self.interrupt) => "interrupted",
            () = received(&mut self.terminate) => "terminated",
            () = received(&mut self.hangup) => "hung up",
        }
    }
}

/// Never without a listener.
async fn received(listener: &mut Option<Signal>) {
    match listener {
        Some(listener) => drop(listener.recv().await),
        None => std::future::pending().await,
    }
}

struct Request<'a> {
    paths: &'a CommandPaths,
    space: &'a SpaceSelector,
    run: &'a CommandRun,
    now: bool,
    admit_as: AdmitAs,
    arrived_at: UnixTime,
}

impl Request<'_> {
    /// A daemon that hangs up first, as a restart does, is asked again, and the
    /// command keeps its place in the queue. Only a daemon that keeps
    /// hanging up before it says what holds the command back is asked ever
    /// later.
    async fn admitted(&self) -> Result<(CommandAdmission, Waited)> {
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
                waited => return Ok((link, waited)),
            }
        }
    }

    async fn send(&self) -> Result<CommandAdmission> {
        let command = (self.run.key.clone(), self.run.configured.clone());
        let asked = (self.admit_as.clone(), self.arrived_at);
        CommandAdmission::request(self.paths, self.space.clone(), command, self.now, asked).await
    }
}

struct AdmittedJobs {
    jobserver: bool,
    tools: Vec<BuildToolName>,
    jobs_at_start: Option<u32>,
    cpu_quota: bool,
    cache_claim: Option<CacheClaimId>,
}

enum Waited {
    Admitted(AdmittedJobs),
    Stopped(String),
    Ended { cause: EndCause, space: SpaceNumber },
    HungUp { waited: bool },
}

impl Waited {
    fn admission(self) -> Result<AdmittedJobs> {
        match self {
            Self::Admitted(jobs) => Ok(jobs),
            Self::Stopped(reason) => bail!("{reason}"),
            Self::Ended { cause, .. } => bail!("{cause}"),
            Self::HungUp { .. } => bail!("the daemon hung up before it admitted the command"),
        }
    }
}

/// Quietly without a key.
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
                cache_claim,
            } => {
                let jobs = AdmittedJobs {
                    jobserver,
                    tools,
                    jobs_at_start,
                    cpu_quota,
                    cache_claim,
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
            AdmissionFrame::End { cause, space } => return Ok(Waited::Ended { cause, space }),
        }
    }
}

async fn recorded(link: &mut CommandAdmission) -> bool {
    loop {
        match link.frame().await {
            Ok(AdmissionFrame::Recorded) => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

enum Again {
    Held(CommandAdmission),
    Ended(RunReport),
    Gone,
}

struct Holding {
    paths: CommandPaths,
    space: SpaceSelector,
    key: CommandKey,
    configured: Option<Configured>,
    shared: std::sync::Weak<Shared>,
    /// The execution of the first run of the request this run reruns.
    first_run: Option<ExecutionId>,
    arrived_at: UnixTime,
}

impl Holding {
    /// A link the daemon dropped, as a restart does, is asked for again as the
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
                            cpu_ms: cpu_time.map(|cpu| millis(cpu.total)),
                            user_ms: cpu_time.and_then(|cpu| cpu.user).map(millis),
                            peak: ByteCount(peak),
                            jobs,
                        };
                        let _ = link.report(report).await;
                    }
                }
                Ok(()) = reads.reported.changed() => {
                    let report = reads.reported.borrow_and_update().clone();
                    if let Some(report) = current_report(report, self.current_pause()) {
                        if let Some(Settled { held, freed, ram }) = report.freed {
                            let freed = RunReport::PauseFreed {
                                held: ByteCount(held),
                                freed: ByteCount(freed),
                                ram: Some(ram_freed(ram)),
                            };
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
                Ok(()) = reads.cut.changed() => {
                    let cut = *reads.cut.borrow_and_update();
                    if let Some(freed) = cut {
                        let cut = RunReport::PauseCut { ram: ram_freed(freed) };
                        let _ = link.report(cut).await;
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

    /// A paused command thaws first, so it can take the stop's signal.
    fn stop(&self, reason: String) {
        if let Some(shared) = self.shared.upgrade() {
            shared.paused.send_replace(None);
            shared.stopped.send_replace(Some(reason));
        }
    }

    fn current_pause(&self) -> Option<u64> {
        let shared = self.shared.upgrade()?;
        Some(shared.pauses.load(Ordering::SeqCst))
    }

    /// The new daemon knows none of them.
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

    fn cancel(&self, reason: String) {
        if let Some(shared) = self.shared.upgrade() {
            shared.cancelled.store(true, Ordering::Relaxed);
        }
        self.stop(reason);
    }

    /// The new daemon admitted it as running, and pauses it again should
    /// higher-ranked work still need its memory.
    fn resume_lost_pause(&self) {
        let paused = (self.shared.upgrade()).is_some_and(|shared| shared.paused.borrow().is_some());
        if paused {
            self.pause(None);
        }
    }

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

    async fn again(&self, end: &mut oneshot::Receiver<RunReport>) -> Again {
        tokio::select! {
            link = self.reconnect() => Again::Held(link),
            ran = &mut *end => ran.map_or(Again::Gone, Again::Ended),
        }
    }

    /// When the daemon does not record it, or there is no link, reports it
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

    /// Each failure, such as a daemon still restarting or a scope not yet
    /// reattached, is tried again after a longer wait.
    async fn reconnect(&self) -> CommandAdmission {
        let attempt = || async {
            let mut link = self.request_again().await?;
            admitted(&mut link, None).await?.admission()?;
            anyhow::Ok(link)
        };
        shoal_retry::until_ok(retries(), attempt).await
    }

    async fn request_again(&self) -> Result<CommandAdmission> {
        let execution = self.registered().await?;
        let shared = self.shared.upgrade().context("the run ended")?;
        let admit_as = AdmitAs::Running {
            execution,
            jobs_at_start: shared.jobs_at_start,
            so_far: Some(shared.recording.so_far()),
            first_run: self.first_run.clone(),
        };
        let request = CommandAdmission::request(
            &self.paths,
            self.space.clone(),
            (self.key.clone(), self.configured.clone()),
            false,
            (admit_as, self.arrived_at),
        );
        request.await
    }

    /// The command starts only after its execution registered, so nothing runs
    /// while this waits, and the daemon checks the renewal against that
    /// execution.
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
