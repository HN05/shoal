//! The admission of `shoal run` commands: each waits in the agent queue at
//! the memory its earlier runs estimate, holds its admission while it runs,
//! reports what it holds, and once it ends reports what it used, which the
//! records of runs keep and the space's log shows. The daemon acknowledges that
//! last report once it has recorded it, then has a run that succeeded attest
//! the CI check its command names.
use crate::follow_ups::{Call, FollowUps};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use shoal_core::{
    build_tools,
    config::{
        Effective,
        repo::{CacheAccess, NeededCache},
    },
};
use shoal_curves::{Cpu, CpuCounter, Forecast};
use shoal_daemon_base::{
    attestations::Attestable,
    callers::Caller,
    events::record_command_ran,
    run_usage::{
        Asked, Interruptions, Jobs, RunKey, RunStop, RunUsage, expected_command_memory,
        expected_jobs, interruptions, record_run, with_lesson,
    },
};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::report_ids::ReportId;
use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    agent_ends::EndCause,
    byte_counts::ByteCount,
    events::CommandRanEvent,
    model::{HeldBy, Space},
    runs::{
        AdmissionFrame, AdmitAs, BuildToolName, CommandKey, Configured, Estimate, RamFreed, RunEnd,
        RunReport, Tokens, pause_is_enough,
    },
    space_names::SpaceSelector,
    time::UnixTime,
};
use shoal_schedule::exclusive::{Need, WhenBusy};
use shoal_schedule::relief::Action;
use shoal_store::applied_reports::apply_once;
use tokio::{
    io::BufReader,
    net::{UnixStream, unix::OwnedReadHalf},
    sync::{mpsc, oneshot},
};

use super::{
    cache_needs::CacheNeeds,
    concurrency::PerJob,
    state::{
        Admitted, ArrivesAs, JobserverKnown, Measured, MeasuredKind, OneShotAdmission, Pausing,
        RunProcesses, Serving,
    },
    store::last_number,
};
use crate::{
    Agents,
    daemon::Daemon,
    log,
    protocol::{self, Body, ErrorCode, Response},
    reliefs::Outcome,
};

/// How often a waiting command learns what holds it.
const HELD_POLL: Duration = Duration::from_secs(2);

/// A command's request for admission.
pub struct CommandRequest {
    pub space: SpaceSelector,
    pub command: CommandKey,
    /// What a configured command runs as.
    pub configured: Option<Configured>,
    /// Admit it at once, whatever the limits.
    pub now: bool,
    pub admit_as: AdmitAs,
    /// When it first asked, none from a wrapper older than that report.
    pub arrived_at: Option<UnixTime>,
    /// Who asked to run it, whose permissions decide what it may attest.
    pub caller: Caller,
}

/// What a command's admission is for: the space it runs in, the repository
/// whose runs estimate it, what they estimate, none before the repository
/// has run a command, the build tools that take its concurrency, whether a
/// CPU quota takes it instead, what matches its curve against its key's
/// earlier runs, and what interrupting it costs.
struct Admitting {
    space: SpaceId,
    repository: RepositoryId,
    estimate: Option<Estimate>,
    per_job: Option<PerJob>,
    tools: Vec<BuildToolName>,
    forecast: Option<Forecast>,
    cpu_quota: bool,
    interruptions: Interruptions,
    pauses: bool,
    /// The caches the command names, and the warmings it may wait for.
    caches: Vec<NeededCache>,
    needs: CacheNeeds,
    exclusive: Vec<Need<String>>,
}

impl Admitting {
    /// Shoal sets a command's jobs only where it knows what a job costs.
    /// A tool that ignores the jobserver costs it nothing, and the
    /// command may run other builds that read it.
    fn jobserver(&self) -> bool {
        self.per_job.is_some()
    }

    fn takes_concurrency(&self) -> bool {
        self.per_job.is_some() && (!self.tools.is_empty() || self.cpu_quota)
    }
}

/// A CPU quota also caps CPU time, so it takes only a command whose key's
/// runs show it ignores the jobserver, and that no build tool reaches.
fn takes_cpu_quota(tools: &[BuildToolName], jobs: Jobs) -> bool {
    tools.is_empty() && jobs.reads_fifo == Some(false)
}

/// Admit the command `request` names, then serve its admission on `stream`
/// until it reports its end or hangs up.
pub async fn admit_command(
    mut stream: UnixStream,
    request_id: u64,
    agents: Arc<Agents>,
    daemon: Arc<dyn Daemon>,
    request: CommandRequest,
    startup: tokio::sync::OwnedRwLockReadGuard<()>,
) -> Result<()> {
    let peer = stream.peer_cred().ok().and_then(|peer| peer.pid());
    let admitting = match agents.admitting(&*daemon, &request, peer).await {
        Ok(admitting) => admitting,
        Err(error) => {
            let body = Body::error(ErrorCode::OperationFailed, format!("{error:#}"));
            return protocol::write(&mut stream, &Response::new(request_id, body)).await;
        }
    };
    protocol::write(&mut stream, &Response::new(request_id, Body::Ok)).await?;
    drop(startup);
    let (stops, stopped) = mpsc::unbounded_channel();
    let (pauses, paused) = mpsc::unbounded_channel();
    let (grants, granted) = mpsc::unbounded_channel();
    let (ends, ended) = mpsc::unbounded_channel();
    let mut admission = agents.request_command(&admitting, &request, stops).await?;
    admission.pauses_with(move |pausing| drop(pauses.send(pausing)));
    admission.ends_with(move |cause| {
        let (kept, ending) = oneshot::channel();
        drop(ends.send((cause.clone(), kept)));
        ending
    });
    // A running command's tools keep the jobs they started with, even where
    // its presets changed since.
    let started_with = started_with(&request.admit_as);
    if admitting.takes_concurrency() || started_with.is_some() {
        admission.takes_concurrency(started_with);
    }
    if admitting.jobserver() {
        let known = match request.admit_as {
            AdmitAs::Running { .. } => JobserverKnown::OnceReported,
            AdmitAs::New | AdmitAs::AfterStop { .. } | AdmitAs::Arrived { .. } => {
                JobserverKnown::Offered
            }
        };
        admission.grants_with(known, move |tokens| {
            let _ = grants.send(tokens);
        });
    }
    agents.admit_fitting(&*daemon).await;
    let (reader, writer) = stream.into_split();
    let mut link = Link {
        writer,
        reports: reports(reader),
        stopped,
        paused,
        granted,
        ended,
        estimate: admitting.estimate,
        jobserver: admitting.jobserver(),
        tools: admitting.tools.clone(),
        cpu_quota: admitting.cpu_quota,
        missed_start: matches!(request.admit_as, AdmitAs::Running { .. }),
    };
    match link.wait(&agents, &mut admission).await? {
        Waited::Admitted => {}
        Waited::Ended(cause, kept) => {
            drop(admission);
            let keeping = link.keep_ended(&agents, &*daemon, &admitting.space, cause);
            let result = keeping.await;
            // Its close tells the stop that the command is kept.
            drop(kept);
            return result;
        }
        Waited::Left => return Ok(()),
    }
    if !admitting.caches.is_empty() {
        (daemon.repositories())
            .take_warmed(&admitting.space, &admitting.caches)
            .await;
    }
    let attestable = attestable(&*daemon, &admitting, &request).await;
    let Some((ran, kept)) = link.serve(&agents, admission).await? else {
        return Ok(());
    };
    let attesting = attesting(&*daemon, attestable, &ran).await;
    // Unacknowledged, the wrapper sends the run again, to a daemon that
    // records it then.
    if agents.record_command(&admitting, request, ran, kept).await {
        link.recorded().await?;
    }
    if let Some(attestable) = attesting {
        agents
            .follow_up(
                &*daemon,
                FollowUps::call(Call::Attest(Box::new(attestable))),
            )
            .await;
    }
    Ok(())
}

/// What `command`, admitted as `admit_as` says, is expected to use, and
/// its runs at known jobs, as its repository's runs say. A rerun after a
/// stop counts its own request's stops, no other's.
fn admitted_estimate(
    state: &shoal_store::State,
    repository: &RepositoryId,
    (command, admit_as): (&CommandKey, &AdmitAs),
) -> (Option<Estimate>, Jobs) {
    let rerun_of = admit_as.first_run();
    let estimate = expected_command_memory(state, repository, command, rerun_of);
    let key = RunKey::Command(command.clone());
    (estimate, expected_jobs(state, repository, &key, rerun_of))
}

/// The execution of the first run of the request a run admitted as
/// `admit_as` serves: its own `execution`, unless it reruns one after a
/// stop.
fn request_of(admit_as: &AdmitAs, execution: Option<ExecutionId>) -> Option<ExecutionId> {
    admit_as.first_run().cloned().or(execution)
}

/// The jobs the tools of a run that `admit_as` admits as running took from
/// an earlier daemon.
fn started_with(admit_as: &AdmitAs) -> Option<u32> {
    match admit_as {
        AdmitAs::Running { jobs_at_start, .. } => *jobs_at_start,
        AdmitAs::New | AdmitAs::AfterStop { .. } | AdmitAs::Arrived { .. } => None,
    }
}

/// The build tools that take the concurrency of the run `request` names in
/// `space`, whose own config may set presets its repository's lacks.
/// Settings that do not resolve set up no preset, as they fail the
/// command's own config too.
fn build_tools_of(settings: Option<&Effective>, request: &CommandRequest) -> Vec<BuildToolName> {
    let presets =
        (settings.and_then(|settings| settings.setup.presets.clone())).unwrap_or_default();
    build_tools::taking_concurrency(&presets, command_words(request))
}

/// Whether the run `request` names may pause: unless its `[commands]` entry
/// says it never does.
fn configured_to_pause(settings: Option<&Effective>, request: &CommandRequest) -> bool {
    let CommandKey::Named(name) = &request.command else {
        return true;
    };
    let entry = settings.and_then(|settings| settings.commands.get(name));
    entry.is_none_or(|entry| entry.pauses)
}

/// The caches the run `request` names needs, as its `[commands]` entry says.
/// A run that has started waits for none and has taken its outputs.
fn named_caches(settings: Option<&Effective>, request: &CommandRequest) -> Vec<NeededCache> {
    match (&request.command, &request.admit_as, settings) {
        (_, AdmitAs::Running { .. }, _) | (CommandKey::Argv(_), ..) | (.., None) => Vec::new(),
        (CommandKey::Named(name), _, Some(settings)) => settings.command_caches(name),
    }
}

/// Which of `caches` it claims as it is admitted.
fn exclusive_needs(settings: Option<&Effective>, caches: &[NeededCache]) -> Vec<Need<String>> {
    let access = |name: &str| Some(settings?.caches.get(name)?.access);
    (caches.iter())
        .filter_map(|NeededCache { name, .. }| {
            let when_busy = match access(name)? {
                CacheAccess::Wait => WhenBusy::Wait,
                CacheAccess::None => WhenBusy::Temporary,
                CacheAccess::Shared | CacheAccess::Copy => return None,
            };
            Some(Need {
                cache: name.clone(),
                when_busy,
            })
        })
        .collect()
}

/// The words the run `request` names runs, as its build tools read them: a
/// configured command's definition, before its placeholders expand.
fn command_words(request: &CommandRequest) -> &[String] {
    match (&request.command, &request.configured) {
        (CommandKey::Argv(argv), _) => argv,
        (CommandKey::Named(_), Some(configured)) => &configured.definition,
        (CommandKey::Named(_), None) => &[],
    }
}

/// What the run `request` asks to admit attests once it succeeds, read as
/// it is admitted. A run admitted again while it runs attests nothing,
/// since no daemon read the workspace as it started.
async fn attestable(
    daemon: &dyn Daemon,
    admitting: &Admitting,
    request: &CommandRequest,
) -> Option<Attestable> {
    if matches!(request.admit_as, AdmitAs::Running { .. }) {
        return None;
    }
    let attestations = daemon.attestations();
    let command = &request.command;
    let configured = request.configured.as_ref();
    (attestations.attestable(&request.caller, &admitting.space, command, configured)).await
}

/// What a run that began as `attestable` attests now that it ended as
/// `ran`: only a run that succeeded, at the commit it began at. Read before
/// the wrapper learns its run was recorded, which lets its caller go on.
async fn attesting(
    daemon: &dyn Daemon,
    attestable: Option<Attestable>,
    ran: &RunReport,
) -> Option<Attestable> {
    let attestable = attestable.filter(|_| ran.succeeded())?;
    let attests = daemon.attestations().still_attests(&attestable).await;
    attests.then_some(attestable)
}

/// The connection of an admitted or waiting command.
struct Link {
    writer: tokio::net::unix::OwnedWriteHalf,
    reports: mpsc::Receiver<Result<RunReport>>,
    /// Why protection stopped the command, once it did.
    stopped: mpsc::UnboundedReceiver<String>,
    /// Each pause of the command for higher-ranked work, and each resume.
    paused: mpsc::UnboundedReceiver<Pausing>,
    granted: mpsc::UnboundedReceiver<u32>,
    /// The cause of the stop of its space that ended it while it waited,
    /// with what tells the stop once the command is kept.
    ended: mpsc::UnboundedReceiver<(EndCause, oneshot::Sender<()>)>,
    /// What the command is admitted at, which a waiting one is told.
    estimate: Option<Estimate>,
    jobserver: bool,
    tools: Vec<BuildToolName>,
    cpu_quota: bool,
    /// Whether an earlier daemon admitted the command, so this one missed
    /// its start.
    missed_start: bool,
}

impl Link {
    /// Serve the admission of the command [`Self::wait`] let start,
    /// returning its run once it reports one, with what its admission kept
    /// of it, or none when it hung up first.
    async fn serve(
        &mut self,
        agents: &Agents,
        admission: OneShotAdmission<'_>,
    ) -> Result<Option<(RunReport, Admitted)>> {
        let admitted = AdmissionFrame::Admitted {
            jobserver: self.jobserver,
            tools: self.tools.clone(),
            jobs_at_start: admission.jobs_at_start(),
            cpu_quota: self.cpu_quota,
            cache_claim: admission.claim(),
        };
        protocol::write(&mut self.writer, &admitted).await?;
        let mut cpu = ReportedCpu::new(self.missed_start);
        let mut pausing = None;
        let mut stopping = None;
        loop {
            tokio::select! {
                Some(reason) = self.stopped.recv() => {
                    let held = admission.frees_by_stopping();
                    stopping = (agents.acting(Action::Stop)).map(|acting| (acting, held));
                    protocol::write(&mut self.writer, &AdmissionFrame::Stop { reason }).await?;
                }
                Some(asked) = self.paused.recv() => {
                    let frame = match asked {
                        Pausing::Pause(reason) => {
                            pausing = agents.acting(Action::Pause);
                            AdmissionFrame::Pause { reason }
                        }
                        Pausing::Resume => AdmissionFrame::Resume,
                        Pausing::Cancel(reason) => AdmissionFrame::Cancel { reason },
                    };
                    protocol::write(&mut self.writer, &frame).await?;
                }
                Some(tokens) = self.granted.recv() => {
                    protocol::write(&mut self.writer, &AdmissionFrame::Grant { tokens }).await?;
                }
                report = self.reports.recv() => match report {
                    Some(Ok(RunReport::Using { memory, swapped, cached, cpu_ms, user_ms, peak, jobs })) => {
                        admission.using(memory.0, swapped.0);
                        admission.caching(cached.0);
                        let spent = |ms: Option<u64>| ms.map(Duration::from_millis);
                        admission.spent(spent(cpu_ms), spent(user_ms));
                        let used = cpu.used(cpu_ms, admission.paused());
                        admission.reads(memory.0.max(peak.0), used, jobs);
                    }
                    Some(Ok(RunReport::Reclaimed { memory, swapped })) => {
                        admission.reclaimed(memory.0, swapped.0);
                    }
                    Some(Ok(RunReport::PauseFreed { held, freed, ram })) => {
                        agents.agent_queue.count_pause(held.0, freed.0);
                        if let Some(ram) = ram {
                            log!("{}", pause_line(&admission.id(), (held.0, freed.0), ram));
                        }
                        if let Some((acting, ram)) = pausing.zip(ram) {
                            agents.acted(acting, paused(ram, true)).await;
                        }
                    }
                    Some(Ok(RunReport::PauseCut { ram })) => {
                        if let Some(acting) = pausing {
                            agents.acted(acting, paused(ram, false)).await;
                        }
                    }
                    Some(Ok(RunReport::Registered { execution })) => {
                        admission.runs_as(Some(RunProcesses::Execution(execution)));
                    }
                    Some(Ok(RunReport::Tokens(tokens))) => report_tokens(agents, &admission, tokens),
                    // Only a waiting command that a stop ended sends it.
                    Some(Ok(RunReport::Stopped { .. })) => {}
                    Some(Ok(ran @ RunReport::Ran { .. })) => {
                        if let Some((acting, held)) = stopping.take() {
                            let outcome = Outcome {
                                held,
                                freed: held,
                                took: acting.elapsed(),
                                finished: true,
                            };
                            agents.acted(acting, outcome).await;
                        }
                        if let RunReport::Ran { curve, .. } = &ran {
                            admission.ended_with(curve);
                        }
                        return Ok(Some((ran, admission.kept())));
                    }
                    Some(Err(_)) | None => return Ok(None),
                },
            }
        }
    }

    /// Wait until `admission` lets the command start, telling it what
    /// holds it whenever that changes, or until it hangs up, is cancelled
    /// or a stop of its space ends it.
    async fn wait(
        &mut self,
        agents: &Agents,
        admission: &mut OneShotAdmission<'_>,
    ) -> Result<Waited> {
        let id = admission.id();
        let mut told: Option<HeldBy> = None;
        loop {
            tokio::select! {
                () = admission.admitted() => return Ok(Waited::Admitted),
                Some(reason) = self.stopped.recv() => {
                    protocol::write(&mut self.writer, &AdmissionFrame::Stop { reason }).await?;
                    return Ok(Waited::Left);
                }
                Some((cause, kept)) = self.ended.recv() => return Ok(Waited::Ended(cause, kept)),
                // A waiting command reports nothing; anything read is its end.
                _ = self.reports.recv() => return Ok(Waited::Left),
                () = tokio::time::sleep(HELD_POLL) => {
                    let held = agents.agent_queue.held_back(&id);
                    if held.is_some() && held != told {
                        let frame = AdmissionFrame::Waiting {
                            held: held.clone(),
                            estimate: self.estimate,
                        };
                        protocol::write(&mut self.writer, &frame).await?;
                        told = held;
                    }
                }
            }
        }
    }

    /// Tell the command that the daemon recorded its run.
    async fn recorded(&mut self) -> Result<()> {
        protocol::write(&mut self.writer, &AdmissionFrame::Recorded).await
    }

    /// Tell the waiting command that a stop of its space, `space`, ended it
    /// for `cause`, and keep the command line it answers with as a stopped
    /// command there, which `shoal resume` lists, ending the handed run it
    /// names.
    async fn keep_ended(
        &mut self,
        agents: &Agents,
        daemon: &dyn Daemon,
        space: &SpaceId,
        cause: EndCause,
    ) -> Result<()> {
        let number = daemon
            .spaces()
            .space(&SpaceSelector::id(space))
            .await?
            .number;
        let end = AdmissionFrame::End {
            cause,
            space: number,
        };
        protocol::write(&mut self.writer, &end).await?;
        let Some(Ok(RunReport::Stopped { argv, run })) = self.reports.recv().await else {
            return Ok(());
        };
        let report = ReportId::generate();
        (agents.keep_ended_command(daemon, space, (argv, report), run)).await?;
        self.recorded().await
    }
}

/// How a command's wait for admission ended.
enum Waited {
    Admitted,
    /// A stop of its space ended it for this cause, which waits until the
    /// command is kept and the sender closes.
    Ended(EndCause, oneshot::Sender<()>),
    /// It hung up, or was cancelled or stopped.
    Left,
}

/// What a pause came to, as its wrapper reported it.
fn paused(ram: RamFreed, finished: bool) -> Outcome {
    Outcome {
        held: ram.held.0,
        freed: ram.freed.0,
        took: Duration::from_millis(ram.took_ms),
        finished,
    }
}

/// What the pause of `id` freed, and whether it would have been judged
/// otherwise by its RAM alone. #6446 decides by what the waiting work needs,
/// and reads here how often the two differ.
fn pause_line(id: &QueueEntryId, (held, freed): (u64, u64), ram: RamFreed) -> String {
    let mib = |bytes: ByteCount| bytes.0 >> 20;
    let verdict = |enough| match enough {
        true => "enough",
        false => "too little",
    };
    let counted = verdict(pause_is_enough(held, freed));
    let by_ram = verdict(pause_is_enough(ram.held.0, ram.freed.0));
    let judged = match counted == by_ram {
        true => counted.to_owned(),
        false => format!("{counted}, but {by_ram} by RAM alone"),
    };
    format!(
        "pause of {id} freed {} of {} MiB in RAM, beside {} MiB already out of it, in {}ms: {judged}",
        mib(ram.freed),
        mib(ram.held),
        mib(ram.swapped),
        ram.took_ms,
    )
}

/// Turns the CPU time a command reports it used since it started into what
/// it used since its previous report.
struct ReportedCpu {
    counter: CpuCounter,
    started: Instant,
    /// Whether the counter holds a total the command reported, from which
    /// it counts. A new command's counts from its start, but a daemon that
    /// missed the start counts from its first report.
    counting: bool,
}

impl ReportedCpu {
    fn new(missed_start: bool) -> Self {
        Self {
            counter: CpuCounter::default(),
            started: Instant::now(),
            counting: !missed_start,
        }
    }

    /// What the command used since its previous report, as it reports
    /// `cpu_ms` now; none while it is `paused`, as its own curve counts
    /// none of that time, nor at a report that only shows what it used
    /// before this daemon admitted it.
    fn used(&mut self, cpu_ms: Option<u64>, paused: bool) -> Option<Cpu> {
        let total = Duration::from_millis(cpu_ms?);
        let at = self.started.elapsed();
        if paused || !self.counting {
            self.counting = true;
            self.counter.skip(at, total);
            return None;
        }
        self.counter.used(at, total)
    }
}

fn report_tokens(agents: &Agents, admission: &OneShotAdmission<'_>, tokens: Tokens) {
    if admission.tokens(tokens) {
        agents.agent_queue.wake();
    }
}

/// The reports `reader` sends, until it fails or hangs up.
fn reports(reader: OwnedReadHalf) -> mpsc::Receiver<Result<RunReport>> {
    let (sender, receiver) = mpsc::channel(4);
    tokio::spawn(async move {
        let mut reader = BufReader::new(reader);
        loop {
            let report = protocol::read::<RunReport>(&mut reader).await;
            let failed = report.is_err();
            if sender.send(report).await.is_err() || failed {
                break;
            }
        }
    });
    receiver
}

impl Agents {
    /// What admitting the command `request` names is for: its space, that
    /// space's repository, the memory the runs there estimate, and the
    /// tools that take its concurrency. A run admitted as running must come
    /// from its execution's wrapper, the `peer` process.
    async fn admitting(
        &self,
        daemon: &dyn Daemon,
        request: &CommandRequest,
        peer: Option<i32>,
    ) -> Result<Admitting> {
        let space = daemon.spaces().space(&request.space).await?;
        if let AdmitAs::Running { execution, .. } = &request.admit_as {
            self.ensure_running_wrapper(execution, &space.id, peer)
                .await?;
        }
        let repository = (space.repository_id().cloned())
            .with_context(|| format!("{} belongs to no repository", space.name))?;
        let settings = daemon.settings().space_settings(&space).await.ok();
        let tools = build_tools_of(settings.as_ref(), request);
        let pauses = configured_to_pause(settings.as_ref(), request);
        let caches = named_caches(settings.as_ref(), request);
        let exclusive = exclusive_needs(settings.as_ref(), &caches);
        let needs = self.command_needs(daemon, &space, &caches).await;
        let state = self.store.state();
        let admitted = (&request.command, &request.admit_as);
        let (estimate, jobs) = admitted_estimate(&state, &repository, admitted);
        let key = RunKey::Command(request.command.clone());
        let per_job = self.per_job_of(estimate, jobs);
        let cpu_quota = takes_cpu_quota(&tools, jobs);
        let asked = Asked {
            key: &key,
            arguments: request.command.arguments(request.configured.as_ref()),
        };
        let forecast = self.forecast(&state, &repository, asked);
        let interruptions = interruptions(&state, &repository, &key);
        Ok(Admitting {
            space: space.id,
            repository,
            estimate,
            per_job,
            tools,
            forecast,
            cpu_quota,
            interruptions,
            pauses,
            caches,
            needs,
            exclusive,
        })
    }

    /// The warmings a command in `space` that names `caches` may wait for. It
    /// waits for none where that cannot be told, since it can start cold.
    async fn command_needs(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        caches: &[NeededCache],
    ) -> CacheNeeds {
        if caches.is_empty() {
            return CacheNeeds::default();
        }
        match daemon.repositories().command_needs(space, caches).await {
            Ok(needs) => needs,
            Err(error) => {
                log!("the caches of a command in {}: {error:#}", space.name);
                CacheNeeds::default()
            }
        }
    }

    /// Refuse a run admitted as the running `execution` in `space` unless
    /// the `peer` asking is that command's wrapper, which alone skips the
    /// wait that `now` needs the `skip_queue` permission for.
    async fn ensure_running_wrapper(
        &self,
        execution: &ExecutionId,
        space: &SpaceId,
        peer: Option<i32>,
    ) -> Result<()> {
        let record = shoal_store::find_execution(&self.store.state(), execution)?;
        let wrapper = record
            .filter(|record| record.space_id == *space && record.agent.is_none())
            .and_then(|record| record.wrapper);
        let peer = peer.and_then(|peer| u32::try_from(peer).ok());
        ensure!(
            wrapper.is_some_and(|wrapper| peer == Some(wrapper.pid)),
            "only the wrapper of command {execution} admits it as running"
        );
        Ok(())
    }

    /// Ask the agent queue to admit the command `request` names, for
    /// `admitting`, at once when it asks `now` or runs already; its stop
    /// sends protection's reason on `stops`.
    async fn request_command(
        &self,
        admitting: &Admitting,
        request: &CommandRequest,
        stops: mpsc::UnboundedSender<String>,
    ) -> Result<OneShotAdmission<'_>> {
        let measured = Measured {
            kind: MeasuredKind::Command(request.command.clone()),
            estimate: admitting.estimate,
            per_job: admitting.per_job,
            needs: admitting.needs.clone(),
            exclusive: admitting.exclusive.clone(),
        };
        let stop = move |reason: &str| drop(stops.send(reason.to_owned()));
        let queue = &self.agent_queue;
        let repository = &admitting.repository;
        let (serving, arrival) = self.place(admitting, request);
        let after_stop = matches!(
            request.admit_as,
            AdmitAs::AfterStop { .. } | AdmitAs::Arrived { .. }
        );
        let asked = (after_stop, arrival);
        let admission = queue.request_arrived(repository, serving, measured, asked, stop);
        admission.interrupts_at(admitting.interruptions);
        if !admitting.pauses {
            admission.never_pauses();
        }
        let forecast = admitting.forecast.clone();
        match &request.admit_as {
            AdmitAs::Running {
                execution, so_far, ..
            } => {
                admission.runs_as(Some(RunProcesses::Execution(execution.clone())));
                // A daemon that missed the run's start matches the curve
                // its wrapper recorded, where the wrapper sent one.
                if let Some((forecast, so_far)) = forecast.zip(so_far.clone()) {
                    admission.forecasts_with(forecast.joined(so_far));
                }
            }
            AdmitAs::New | AdmitAs::AfterStop { .. } | AdmitAs::Arrived { .. } => {
                if let Some(forecast) = forecast {
                    admission.forecasts_with(forecast);
                }
            }
        }
        if matches!(request.admit_as, AdmitAs::Running { .. }) {
            admission.admit_running();
            return Ok(admission);
        }
        // A removal cancels the commands waiting in its space once it
        // reserved the space. Checked after the request joined the queue,
        // so either that cancel or this check sees it.
        if self.space_removed(&admitting.space) {
            self.cancel_removed_commands(&admitting.space);
        } else if request.now {
            let name = request.command.to_string();
            if let Err(refused) = self.start_oneshot_now(&admission.id(), &name).await {
                self.agent_queue
                    .cancel_waiting(&admission.id(), &format!("{refused:#}"));
            }
        }
        Ok(admission)
    }

    /// Cancel the commands waiting to run in `space`, whose removal began.
    pub fn cancel_removed_commands(&self, space: &SpaceId) {
        (self.agent_queue).cancel_waiting_in(space, "its space was removed");
    }

    /// Whether a removal of `space` began or its record went.
    fn space_removed(&self, space: &SpaceId) -> bool {
        self.removals.being_removed(space)
            || !shoal_store::spaces::exists(&self.store.state(), space)
    }

    /// Where the command `request` names, for `admitting`, waits: where its
    /// run before waited, while the daemon knows that run, else by when it
    /// first asked, so a restart of the daemon costs it no place.
    fn place(&self, admitting: &Admitting, request: &CommandRequest) -> (Serving, ArrivesAs) {
        if let AdmitAs::AfterStop {
            stopped: Some(stopped),
            ..
        } = &request.admit_as
            && let Some(place) =
                (self.agent_queue).place_of(stopped, &admitting.space, &request.command)
        {
            return (place.serving, ArrivesAs::Again(place.arrival));
        }
        let serving = Serving {
            space: admitting.space.clone(),
            queued_after: last_number(&self.store.state()),
        };
        let carried = match &request.admit_as {
            AdmitAs::Arrived { at } => Some(*at),
            _ => None,
        };
        let asked = (request.arrived_at.or(carried)).map_or(ArrivesAs::New, ArrivesAs::At);
        (serving, asked)
    }

    /// Admit the waiting work that fits now, as the queue's next pass would,
    /// so a command that fits starts without waiting for that pass, as a
    /// launch does. A failure leaves the work to that pass.
    async fn admit_fitting(&self, daemon: &dyn Daemon) {
        let admitted = async {
            let _gate = self.claim_admission().await?;
            self.admit_waiting(daemon, None).await
        };
        if let Err(error) = admitted.await {
            log!("agent queue: {error:#}");
        }
    }

    /// Keep the run `ran` of `command`, with what its admission `kept`, for
    /// its estimate and the space's log, unless the daemon kept that report
    /// before. False when it could not keep it, which it logs.
    async fn record_command(
        &self,
        admitting: &Admitting,
        request: CommandRequest,
        ran: RunReport,
        kept: Admitted,
    ) -> bool {
        let RunReport::Ran {
            report,
            peak,
            duration_ms,
            end,
            succeeded,
            oom_killed,
            curve,
        } = ran
        else {
            return false;
        };
        let run = RunUsage {
            ended_at: UnixTime::now(),
            peak_memory: peak.0,
            duration: Duration::from_millis(duration_ms),
            whole: end == RunEnd::Finished,
            oom_killed,
            estimate: kept.estimate_at(curve.most_jobs()),
            pauses: kept.pauses,
            stop: kept.stop.as_ref().map(RunStop::of_command),
            curve,
            after_stop: kept.after_stop,
            failed: end == RunEnd::Finished && !succeeded,
            shortfall: kept.shortfall,
            request: request_of(&request.admit_as, kept.execution),
            lesson: None,
            arguments: request.command.arguments(request.configured.as_ref()),
        };
        let command = request.command;
        let key = RunKey::Command(command.clone());
        let run = with_lesson(&self.store.state(), &admitting.repository, &key, run);
        let event = CommandRanEvent {
            command,
            peak,
            duration_ms,
            end,
            oom_killed,
            estimate: admitting.estimate,
            stop: kept.stop,
            predicted: kept.predicted,
        };
        let (space, repository) = (admitting.space.clone(), admitting.repository.clone());
        let record = move |tx: &shoal_store::Write<'_>| {
            record_run(tx, &repository, &key, &run);
            record_command_ran(tx, &space, &event)
        };
        let recorded = (self.store)
            .write(move |tx| apply_once(tx, &report, record))
            .await;
        if let Err(error) = &recorded {
            crate::log!(
                "run of a command in {} not recorded: {error:#}",
                admitting.space
            );
        }
        recorded.is_ok()
    }
}

#[cfg(test)]
mod runaway;
#[cfg(test)]
mod tests;
