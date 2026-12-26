use shoal_daemon_base::callers::Caller;
use std::sync::Arc;
use std::time::Duration;

use shoal_curves::{Programs, READ_STEP, Reading, Recording};
use shoal_daemon_base::{
    events,
    run_usage::{RunKey, RunStop, expected_memory, runs_since},
};
use shoal_protocol::{
    byte_counts::ByteCount,
    events::{CommandRanEvent, EventItem, SpaceEvent},
    model::Workspace,
    protocol::{Body, Response},
    runs::{
        AdmissionFrame, AdmitAs, BuildToolName, CommandKey, CommandStop, Configured, Estimate,
        EstimateSource, Margin, RunEnd, RunReport,
    },
    space_names::SpaceSelector,
    time::UnixTime,
};
use shoal_store::test_support::seeds;
use tokio::{io::BufReader, net::UnixStream, task::JoinHandle};

use super::{CommandRequest, admit_command};
use crate::queue::state::WaitingOneShot;
use crate::shutdown_stop::{HandoverWindow, Shutdown};
use crate::{daemon::Daemon, protocol, stand_in::Fixture, state::QueueKind};
use shoal_schedule::stopping::RunningJob;

const GIB: u64 = 1 << 30;

/// The wrapper's side of a command's admission, with the daemon's.
struct Wrapper {
    reader: BufReader<tokio::net::unix::OwnedReadHalf>,
    writer: tokio::net::unix::OwnedWriteHalf,
    served: JoinHandle<anyhow::Result<()>>,
}

impl Wrapper {
    async fn frame(&mut self) -> AdmissionFrame {
        protocol::read(&mut self.reader).await.unwrap()
    }

    /// Report `ran` and hang up, once the daemon says it recorded it,
    /// passing over the grants of tokens to its jobserver.
    async fn end(mut self, ran: RunReport) {
        protocol::write(&mut self.writer, &ran).await.unwrap();
        let recorded = loop {
            match self.frame().await {
                AdmissionFrame::Grant { .. } => {}
                frame => break frame,
            }
        };
        assert_eq!(recorded, AdmissionFrame::Recorded);
        drop(self.writer);
        self.served.await.unwrap().unwrap();
    }
}

fn fixture() -> impl Future<Output = Fixture> {
    Fixture::with_config("[machine.overload.disk]\nenabled = false")
}

/// Ask for admission of `shoal run test` in `workspace`, `now` or as the
/// queue admits it.
async fn admit(fixture: &Fixture, workspace: &Workspace, now: bool) -> Wrapper {
    admit_command_key(fixture, workspace, test_command(), now).await
}

/// Ask for admission of `command` in `workspace`, `now` or as the queue
/// admits it.
async fn admit_command_key(
    fixture: &Fixture,
    workspace: &Workspace,
    command: CommandKey,
    now: bool,
) -> Wrapper {
    let (response, wrapper) = request(fixture, workspace, command, now, AdmitAs::New).await;
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);
    wrapper
}

fn test_command() -> CommandKey {
    CommandKey::Named("test".into())
}

/// Ask for admission of `command` in `workspace` as `admit_as` says, with
/// the daemon's answer.
async fn request(
    fixture: &Fixture,
    workspace: &Workspace,
    command: CommandKey,
    now: bool,
    admit_as: AdmitAs,
) -> (Response, Wrapper) {
    request_arrived(fixture, workspace, command, now, (admit_as, None)).await
}

/// [`request`] from a wrapper that first asked at `arrived_at`.
async fn request_arrived(
    fixture: &Fixture,
    workspace: &Workspace,
    command: CommandKey,
    now: bool,
    (admit_as, arrived_at): (AdmitAs, Option<UnixTime>),
) -> (Response, Wrapper) {
    let (client, server) = UnixStream::pair().unwrap();
    // A configured command runs in full, as its wrapper read it.
    let configured = matches!(command, CommandKey::Named(_)).then(|| Configured {
        definition: vec!["cargo".into(), "test".into()],
        forwarded_arguments: false,
    });
    let request = CommandRequest {
        space: SpaceSelector::id(&workspace.id),
        command,
        configured,
        now,
        admit_as,
        arrived_at,
        caller: Caller::root().clone(),
    };
    let startup = Arc::new(tokio::sync::RwLock::new(())).read_owned().await;
    let daemon: Arc<dyn Daemon> = fixture.daemon.clone();
    let served = tokio::spawn(admit_command(
        server,
        1,
        fixture.agents.clone(),
        daemon,
        request,
        startup,
    ));
    let (reader, writer) = client.into_split();
    let mut reader = BufReader::new(reader);
    let response: Response = protocol::read(&mut reader).await.unwrap();
    let wrapper = Wrapper {
        reader,
        writer,
        served,
    };
    (response, wrapper)
}

fn whole_run(peak: u64) -> RunReport {
    reported_run("run", peak)
}

/// A whole run that reached `peak`, reported as `report`.
fn reported_run(report: &str, peak: u64) -> RunReport {
    RunReport::Ran {
        report: report.into(),
        peak: ByteCount(peak),
        duration_ms: 60_000,
        end: RunEnd::Finished,
        succeeded: true,
        oom_killed: false,
        curve: Default::default(),
    }
}

#[tokio::test]
async fn a_command_runs_once_admitted_and_its_run_estimates_the_next() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    // It fits, so its request admits it without the queue's pass. Its
    // second run makes the prediction error an estimate needs.
    for report in ["first", "second"] {
        let mut wrapper = admit(&fixture, &workspace, false).await;
        assert!(matches!(
            wrapper.frame().await,
            AdmissionFrame::Admitted { .. }
        ));
        wrapper.end(reported_run(report, 3 * GIB)).await;
    }
    let key = RunKey::Command(CommandKey::Named("test".into()));
    let repository = workspace.repository_id().clone();
    let expected = expected_memory(&fixture.agents.store.state(), &repository, &key, None);
    assert_eq!(expected.map(|estimate| estimate.memory), Some(3 * GIB));

    let kept = runs_since(
        &fixture.agents.store.state(),
        shoal_protocol::time::UnixTime::EPOCH,
    )
    .unwrap();
    let arguments: Vec<_> = kept.iter().map(|run| run.usage.arguments).collect();
    assert_eq!(arguments, [Some(false), Some(false)]);
}
#[tokio::test]
async fn a_command_runs_under_a_jobserver_once_its_estimate_is_known() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    let mut jobservers = Vec::new();
    for report in ["first", "second", "third"] {
        let mut wrapper = admit(&fixture, &workspace, true).await;
        let AdmissionFrame::Admitted { jobserver, .. } = wrapper.frame().await else {
            panic!("the command is admitted");
        };
        jobservers.push(jobserver);
        wrapper.end(reported_run(report, 3 * GIB)).await;
    }
    assert_eq!(jobservers, [false, false, true]);
}

/// How the daemon admits `command` in `fixture` on each of three runs,
/// once its third knows its estimate: whether it runs a jobserver, the
/// tools it names, and whether it took jobs at its start.
async fn three_admissions(
    fixture: &Fixture,
    command: CommandKey,
    runs_show: FifoUse,
) -> Vec<(bool, Vec<BuildToolName>, bool, bool)> {
    let workspace = fixture.workspace("api").await;
    let mut admitted = Vec::new();
    for report in ["first", "second", "third"] {
        let mut wrapper = admit_command_key(fixture, &workspace, command.clone(), false).await;
        let admission = loop {
            match wrapper.frame().await {
                AdmissionFrame::Admitted {
                    jobserver,
                    tools,
                    jobs_at_start,
                    cpu_quota,
                    ..
                } => {
                    let started = jobs_at_start.is_some_and(|jobs| jobs >= 1);
                    break (jobserver, tools, started, cpu_quota);
                }
                AdmissionFrame::Waiting { .. } => {}
                frame => panic!("the command is admitted, not {frame:?}"),
            }
        };
        admitted.push(admission);
        wrapper.end(run_showing(report, runs_show)).await;
    }
    admitted
}

/// What a run's one step showed of its fifo, as its curve stores it.
#[derive(Clone, Copy)]
enum FifoUse {
    Unknown,
    Ignored,
    Read,
}

/// A whole run of 3 GiB, reported as `report`, whose one step showed
/// `fifo`.
fn run_showing(report: &str, fifo: FifoUse) -> RunReport {
    let fifo = match fifo {
        FifoUse::Unknown => "unknown",
        FifoUse::Ignored => "ignored",
        FifoUse::Read => "read",
    };
    let curve = serde_json::json!({
        "step_seconds": 5,
        "programs": [],
        "steps": [[3 * GIB, null, 1, [], fifo]],
    });
    let RunReport::Ran {
        report,
        peak,
        duration_ms,
        end,
        succeeded,
        oom_killed,
        ..
    } = reported_run(report, 3 * GIB)
    else {
        unreachable!("a reported run is one that ran")
    };
    RunReport::Ran {
        report,
        peak,
        duration_ms,
        end,
        succeeded,
        oom_killed,
        curve: serde_json::from_value(curve).unwrap(),
    }
}

#[tokio::test]
async fn an_xcodebuild_run_names_its_tool_and_takes_its_jobs_as_it_starts() {
    let command = CommandKey::Argv(vec!["xcodebuild".into(), "test".into()]);
    let admitted = three_admissions(&fixture().await, command, FifoUse::Unknown).await;
    // Until its estimate is known, it takes no jobs, but its tool still
    // counts what it causes outside the run.
    let xcode = vec![BuildToolName::Xcode];
    assert_eq!(
        admitted,
        [
            (false, xcode.clone(), false, false),
            (false, xcode.clone(), false, false),
            (true, xcode, true, false)
        ]
    );
}

#[tokio::test]
async fn a_command_whose_runs_ignored_their_fifo_takes_a_cpu_quota() {
    let command = CommandKey::Argv(vec!["go".into(), "test".into(), "./...".into()]);
    let admitted = three_admissions(&fixture().await, command, FifoUse::Ignored).await;
    assert_eq!(admitted[2], (true, Vec::new(), true, true));
}

#[tokio::test]
async fn a_command_whose_runs_read_their_fifo_takes_no_cpu_quota() {
    let command = CommandKey::Argv(vec!["make".into(), "test".into()]);
    let admitted = three_admissions(&fixture().await, command, FifoUse::Read).await;
    assert_eq!(admitted[2], (true, Vec::new(), false, false));
}

#[tokio::test]
async fn a_build_under_the_xcode_preset_keeps_its_jobserver() {
    let config = "setup.presets = [\"xcode\"]\n[machine.overload.disk]\nenabled = false";
    let fixture = Fixture::with_config(config).await;
    let command = CommandKey::Argv(vec!["cargo".into(), "build".into()]);
    let admitted = three_admissions(&fixture, command, FifoUse::Unknown).await;
    assert_eq!(admitted[2], (true, vec![BuildToolName::Xcode], true, false));
}

/// The `Command ran` entries of the journal.
async fn command_runs(fixture: &Fixture) -> Vec<CommandRanEvent> {
    let page = events::page(&fixture.agents.store, None, None, 1000);
    let (items, _) = page.await.unwrap();
    let ran = |item: EventItem| match item {
        EventItem::Event(event) => match event.details.event {
            SpaceEvent::CommandRan { command } => Some(*command),
            _ => None,
        },
        _ => None,
    };
    items.into_iter().filter_map(ran).collect()
}

#[tokio::test]
async fn a_run_reported_again_is_recorded_once() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    // The second admission is the one a wrapper asks for again when it
    // read no acknowledgement of the first's report.
    for _ in 0..2 {
        let mut wrapper = admit(&fixture, &workspace, true).await;
        assert!(matches!(
            wrapper.frame().await,
            AdmissionFrame::Admitted { .. }
        ));
        wrapper.end(whole_run(3 * GIB)).await;
    }
    assert_eq!(command_runs(&fixture).await.len(), 1);
}

#[tokio::test]
async fn only_a_run_that_succeeded_attests_its_check() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    for (report, succeeded) in [("failed", false), ("passed", true)] {
        let mut wrapper = admit(&fixture, &workspace, true).await;
        assert!(matches!(
            wrapper.frame().await,
            AdmissionFrame::Admitted { .. }
        ));
        let mut ran = reported_run(report, GIB);
        if let RunReport::Ran { succeeded: run, .. } = &mut ran {
            *run = succeeded;
        }
        wrapper.end(ran).await;
    }
    let attested = fixture.recorded.attested.lock().unwrap().clone();
    let commands: Vec<_> = (attested.iter())
        .map(|attested| (attested.workspace.clone(), attested.command.as_str()))
        .collect();
    assert_eq!(commands, [(workspace.id.clone(), "test")]);
}

#[tokio::test]
async fn a_waiting_command_attests_the_commit_it_is_admitted_at() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    fixture.agents.suspend_queue(true).await;
    let mut wrapper = admit(&fixture, &workspace, false).await;
    let daemon = &*fixture.daemon;
    while fixture
        .agents
        .queue_entries(daemon)
        .await
        .unwrap()
        .is_empty()
    {
        tokio::task::yield_now().await;
    }
    // The agent commits while its run waits.
    *fixture.recorded.attested_head.lock().unwrap() = Some("2222222".into());
    fixture.agents.suspend_queue(false).await;
    let gate = fixture.agents.claim_admission().await.unwrap();
    fixture.agents.admit_waiting(daemon, None).await.unwrap();
    drop(gate);
    let admitted = loop {
        match wrapper.frame().await {
            AdmissionFrame::Waiting { .. } => {}
            frame => break frame,
        }
    };
    assert!(matches!(admitted, AdmissionFrame::Admitted { .. }));
    wrapper.end(whole_run(GIB)).await;
    let attested = fixture.recorded.attested.lock().unwrap().clone();
    let commits: Vec<_> = attested
        .iter()
        .map(|attested| attested.commit.as_str())
        .collect();
    assert_eq!(commits, ["2222222"]);
}

/// The commits the fixture's runs attested.
fn attested_commits(fixture: &Fixture) -> Vec<String> {
    let attested = fixture.recorded.attested.lock().unwrap();
    (attested.iter())
        .map(|attested| attested.commit.as_str().to_owned())
        .collect()
}

#[tokio::test]
async fn a_run_attests_only_at_the_commit_it_ends_at_before_its_caller_goes_on() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    let head = |commit: &str| *fixture.recorded.attested_head.lock().unwrap() = Some(commit.into());
    // The agent commits while its run goes on.
    head("1111111");
    let mut wrapper = admit(&fixture, &workspace, true).await;
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
    head("2222222");
    wrapper.end(whole_run(GIB)).await;
    assert_eq!(attested_commits(&fixture), Vec::<String>::new());
    // The agent commits once its run is recorded, while the daemon still
    // serves the run's end.
    let mut wrapper = admit(&fixture, &workspace, true).await;
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
    protocol::write(&mut wrapper.writer, &whole_run(GIB))
        .await
        .unwrap();
    assert_eq!(wrapper.frame().await, AdmissionFrame::Recorded);
    head("3333333");
    drop(wrapper.writer);
    wrapper.served.await.unwrap().unwrap();
    assert_eq!(attested_commits(&fixture), ["2222222"]);
}

#[tokio::test]
async fn new_arguments_are_admitted_at_their_family_s_median() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    let argv = |filter: &str| {
        let words = ["cargo", "nextest", "run", "-E", filter];
        CommandKey::Argv(words.map(str::to_owned).to_vec())
    };
    // The second run of test(a) gives the repository an error.
    for (filter, report, peak) in [
        ("test(a)", "a", 6 * GIB),
        ("test(a)", "a again", 6 * GIB),
        ("test(b)", "b", 2 * GIB),
        ("test(c)", "c", 7 * GIB),
    ] {
        let mut wrapper = admit_command_key(&fixture, &workspace, argv(filter), true).await;
        assert!(matches!(
            wrapper.frame().await,
            AdmissionFrame::Admitted { .. }
        ));
        wrapper.end(reported_run(report, peak)).await;
    }
    let mut wrapper = admit_command_key(&fixture, &workspace, argv("test(d)"), true).await;
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
    wrapper.end(whole_run(GIB)).await;
    let estimates: Vec<_> = (command_runs(&fixture).await.into_iter())
        .map(|ran| ran.estimate)
        .collect();
    let margin = Margin {
        memory: 0,
        errors: EstimateSource::Repository,
    };
    // Every run took as long, so the family's duration misses by nothing.
    let duration = shoal_protocol::runs::ExpectedDuration {
        seconds: 60,
        margin: 0,
        source: EstimateSource::Family,
        errors: EstimateSource::Repository,
    };
    let family = Estimate {
        memory: 6 * GIB,
        source: EstimateSource::Family,
        margin: Some(margin),
        duration: Some(duration),
    };
    assert_eq!(
        estimates.first(),
        Some(&None),
        "the first command has no estimate"
    );
    assert_eq!(estimates.last(), Some(&Some(family)));
}

#[tokio::test]
async fn protection_stops_an_admitted_command_and_its_run_names_the_reading() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    let mut wrapper = admit(&fixture, &workspace, true).await;
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
    let running = fixture.agents.agent_queue.running_measured();
    let [command] = running.as_slice() else {
        panic!("one command runs");
    };
    assert_eq!(command.space.as_ref(), Some(&workspace.id));
    let queue = &fixture.agents.agent_queue;
    let stop = CommandStop::Protection {
        reading: shoal_protocol::test_support::pressure::IN_USE,
    };
    assert!(queue.stop_measured(&command.id, stop.clone(), "memory pressure"));
    assert!(!queue.stop_measured(&command.id, stop.clone(), "memory pressure"));
    assert_eq!(
        wrapper.frame().await,
        AdmissionFrame::Stop {
            reason: "memory pressure".into()
        }
    );
    wrapper.end(stopped_run(GIB)).await;
    let runs = command_runs(&fixture).await;
    let stops: Vec<_> = runs.iter().map(|ran| (ran.end, ran.stop.clone())).collect();
    assert_eq!(stops, [(RunEnd::Stopped, Some(stop))]);
    let since = shoal_protocol::time::UnixTime::from_seconds(0);
    let recorded = runs_since(&fixture.agents.store.state(), since).unwrap();
    let causes: Vec<_> = recorded.iter().map(|run| run.usage.stop).collect();
    assert_eq!(causes, [Some(RunStop::Protection)]);
}

/// A run that a stop cut short after it reached `peak`.
fn stopped_run(peak: u64) -> RunReport {
    RunReport::Ran {
        report: "stopped".into(),
        peak: ByteCount(peak),
        duration_ms: 60_000,
        end: RunEnd::Stopped,
        succeeded: false,
        oom_killed: false,
        curve: Default::default(),
    }
}

/// Admit `shoal run test` as `admit_as` says, as `execution`, and stop it
/// for protection once it reached `peak`, with what admission counted it
/// at.
async fn stopped_for_protection(
    fixture: &Fixture,
    workspace: &Workspace,
    (admit_as, execution): (AdmitAs, &str),
    peak: u64,
) -> u64 {
    let (response, mut wrapper) = request(fixture, workspace, test_command(), true, admit_as).await;
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
    let registered = RunReport::Registered {
        execution: execution.into(),
    };
    protocol::write(&mut wrapper.writer, &registered)
        .await
        .unwrap();
    let queue = &fixture.agents.agent_queue;
    let [running] = queue.running_measured().try_into().ok().unwrap();
    while queue.measured_processes(&running.id).is_none() {
        tokio::task::yield_now().await;
    }
    let stop = CommandStop::Protection {
        reading: shoal_protocol::test_support::pressure::IN_USE,
    };
    assert!(queue.stop_measured(&running.id, stop, "memory pressure"));
    let stopped = loop {
        match wrapper.frame().await {
            AdmissionFrame::Grant { .. } => {}
            frame => break frame,
        }
    };
    assert!(
        matches!(stopped, AdmissionFrame::Stop { .. }),
        "{stopped:?}"
    );
    let mut ran = stopped_run(peak);
    if let RunReport::Ran { report, .. } = &mut ran {
        *report = execution.into();
    }
    wrapper.end(ran).await;
    running.expected
}

#[tokio::test]
async fn a_rerun_after_a_stop_is_its_first_run_s_request_and_keeps_its_floor() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    for report in ["first", "second", "third"] {
        let mut wrapper = admit(&fixture, &workspace, true).await;
        wrapper.frame().await;
        wrapper.end(reported_run(report, GIB)).await;
    }
    let mut admit_as = AdmitAs::New;
    for execution in ["e1", "e2"] {
        let run = (admit_as.clone(), execution);
        stopped_for_protection(&fixture, &workspace, run, 3 * GIB).await;
        admit_as = admit_as.rerun_after(Some(execution.into()));
    }

    let third = stopped_for_protection(&fixture, &workspace, (admit_as, "e3"), GIB).await;
    let new = stopped_for_protection(&fixture, &workspace, (AdmitAs::New, "e4"), GIB).await;

    assert!(third >= 3 * GIB, "the rerun counts at {third}");
    assert!(new < 3 * GIB, "the new request counts at {new}");
    let since = shoal_protocol::time::UnixTime::from_seconds(0);
    let recorded = runs_since(&fixture.agents.store.state(), since).unwrap();
    let requests: Vec<_> = (recorded.iter().skip(3))
        .map(|run| run.usage.request.as_ref().map(ToString::to_string))
        .collect();
    let request = |id: &str| Some(id.to_owned());
    assert_eq!(
        requests,
        [request("e1"), request("e1"), request("e1"), request("e4")]
    );
}

#[tokio::test]
async fn a_command_admission_grants_holds_the_displacement_it_was_among() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    // A suspended queue admits nothing, so the command waits.
    fixture.agents.suspend_queue(true).await;
    let mut wrapper = admit(&fixture, &workspace, false).await;
    let daemon = &*fixture.daemon;
    let id = loop {
        let entries = fixture.agents.queue_entries(daemon).await.unwrap();
        if let Some(entry) = entries.first() {
            break entry.id.clone();
        }
        tokio::task::yield_now().await;
    };
    let queue = &fixture.agents.agent_queue;
    queue.displace_agents([("idle".into(), vec![id.clone()])].into());
    fixture.agents.suspend_queue(false).await;
    crate::queue::tests::dispatch(&fixture).await;
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
    // The run never claims again, so it holds the agent's displacement.
    assert_eq!(queue.displaced_agents().admitted, [id].into());
}

#[tokio::test]
async fn a_waiting_command_is_listed_and_cancelled_in_the_queue() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    // A suspended queue admits nothing, so the command waits.
    fixture.agents.suspend_queue(true).await;
    let mut wrapper = admit(&fixture, &workspace, false).await;
    let daemon = &*fixture.daemon;
    let entries = loop {
        let entries = fixture.agents.queue_entries(daemon).await.unwrap();
        if !entries.is_empty() {
            break entries;
        }
        tokio::task::yield_now().await;
    };
    let [entry] = entries.as_slice() else {
        panic!("one entry waits");
    };
    assert_eq!(entry.kind, QueueKind::Command);
    assert_eq!(entry.command.as_deref(), Some("test"));
    assert_eq!(entry.space_id.as_ref(), Some(&workspace.id));
    let removed = fixture
        .agents
        .queue_remove(daemon, entry.id.as_str(), Caller::root());
    removed.await.unwrap();
    assert!(matches!(wrapper.frame().await, AdmissionFrame::Stop { .. }));
}

#[tokio::test]
async fn a_waiting_command_a_shutdown_ends_is_kept_for_resume() {
    let fixture = fixture().await;
    let (api, web) = (
        fixture.workspace("api").await,
        fixture.workspace("web").await,
    );
    fixture.agents.suspend_queue(true).await;
    let mut ended = admit(&fixture, &api, false).await;
    let mut waiting = admit(&fixture, &web, false).await;
    let queue = fixture.agents.agent_queue();
    while queue.waiting_oneshots().len() < 2 {
        tokio::task::yield_now().await;
    }
    let cause = shoal_protocol::agent_ends::EndCause::Shutdown;

    let ending = queue.end_waiting_commands(|space| *space == api.id, &cause);
    assert_eq!(ending.len(), 1);

    let end = AdmissionFrame::End {
        cause,
        space: api.number,
    };
    assert_eq!(skip_waits(&mut ended).await, end);
    let argv = vec!["cargo".to_owned(), "test".to_owned()];
    let stopped = RunReport::Stopped {
        argv: argv.clone(),
        run: None,
    };
    protocol::write(&mut ended.writer, &stopped).await.unwrap();
    assert_eq!(ended.frame().await, AdmissionFrame::Recorded);
    ended.served.await.unwrap().unwrap();
    for kept in ending {
        // It closes once the command is kept.
        kept.await.unwrap_err();
    }
    let saved = fixture.agents.saved(&api.id).await.unwrap();
    let commands: Vec<_> = saved.commands.into_iter().map(|saved| saved.argv).collect();
    assert_eq!(commands, [argv]);
    // A space the stop leaves alone keeps its command waiting.
    for entry in queue.waiting_oneshots() {
        queue.admit_oneshot(&entry.id);
    }
    assert!(matches!(
        skip_waits(&mut waiting).await,
        AdmissionFrame::Admitted { .. }
    ));
}

#[tokio::test]
async fn a_shutdown_keeps_the_commands_waiting_outside_ci_jobs_and_ends_their_runs_first() {
    let fixture = fixture().await;
    let (api, job) = (
        fixture.workspace("api").await,
        fixture.workspace("job").await,
    );
    (fixture.recorded.running_jobs.lock().unwrap()).push(RunningJob {
        space: job.id.clone(),
        started: UnixTime::now(),
    });
    let space = api.id.clone();
    (fixture.agents.store)
        .write(move |tx| {
            crate::handed_runs::tests::record_run(tx, &space);
            Ok(())
        })
        .await
        .unwrap();
    let mut ended = waiting(&fixture, &api).await;
    let in_job = waiting(&fixture, &job).await;
    let argv = vec!["cargo".to_owned(), "test".to_owned()];
    // A runner cannot report the run's end to a daemon that no longer
    // accepts connections, so the command's answer names the run.
    let answer = async {
        let end = skip_waits(&mut ended).await;
        assert!(matches!(end, AdmissionFrame::End { .. }), "{end:?}");
        let run = Some("run".into());
        let stopped = RunReport::Stopped {
            argv: argv.clone(),
            run,
        };
        protocol::write(&mut ended.writer, &stopped).await.unwrap();
        assert_eq!(ended.frame().await, AdmissionFrame::Recorded);
    };
    let stop = async {
        let window = HandoverWindow::Own(Duration::ZERO);
        let daemon = &*fixture.daemon;
        let agents = &fixture.agents;
        agents
            .stop_for_shutdown_of(daemon, Shutdown::System, window)
            .await;
        // What the final packages carry.
        let unended = agents.unended_runs();
        (agents.saved(&api.id).await.unwrap(), unended)
    };

    let ((), (saved, unended)) = tokio::join!(answer, stop);

    let commands: Vec<_> = saved.commands.into_iter().map(|saved| saved.argv).collect();
    assert_eq!(commands, [argv]);
    assert!(unended.is_empty(), "{unended:?}");
    let queue = fixture.agents.agent_queue();
    let waits: Vec<_> = (queue.waiting_oneshots().into_iter())
        .filter_map(|entry| entry.serving.map(|serving| serving.space))
        .collect();
    assert_eq!(waits, std::slice::from_ref(&job.id));
    drop(in_job.writer);
    in_job.served.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_pause_leaves_a_waiting_command_waiting() {
    let fixture = fixture().await;
    let api = fixture.workspace("api").await;
    let wrapper = waiting(&fixture, &api).await;
    let window = HandoverWindow::Own(Duration::ZERO);

    (fixture.agents)
        .stop_for_shutdown_of(&*fixture.daemon, Shutdown::Pause, window)
        .await;

    let queue = fixture.agents.agent_queue();
    assert_eq!(queue.waiting_oneshots().len(), 1);
    let saved = fixture.agents.saved(&api.id).await.unwrap();
    assert!(saved.commands.is_empty());
    drop(wrapper.writer);
    wrapper.served.await.unwrap().unwrap();
}

/// A command in `workspace` that waits for the held queue.
async fn waiting(fixture: &Fixture, workspace: &Workspace) -> Wrapper {
    fixture.agents.suspend_queue(true).await;
    let wrapper = admit(fixture, workspace, false).await;
    let queue = fixture.agents.agent_queue();
    let waits = |entry: &WaitingOneShot| {
        (entry.serving.as_ref()).is_some_and(|serving| serving.space == workspace.id)
    };
    while !queue.waiting_oneshots().iter().any(waits) {
        tokio::task::yield_now().await;
    }
    wrapper
}

/// The next frame `wrapper` reads that does not say what it waits for.
async fn skip_waits(wrapper: &mut Wrapper) -> AdmissionFrame {
    loop {
        match wrapper.frame().await {
            AdmissionFrame::Waiting { .. } => {}
            frame => return frame,
        }
    }
}

#[tokio::test]
async fn a_stop_of_its_space_cancels_a_waiting_command() {
    let fixture = fixture().await;
    let (api, web) = (
        fixture.workspace("api").await,
        fixture.workspace("web").await,
    );
    // A suspended queue admits nothing, so both commands wait.
    fixture.agents.suspend_queue(true).await;
    let mut stopped = admit(&fixture, &api, false).await;
    let mut waiting = admit(&fixture, &web, false).await;
    let queue = fixture.agents.agent_queue();
    // An admission pass that read the queue before the stop.
    let pass = loop {
        let waiting = queue.waiting_oneshots();
        if waiting.len() == 2 {
            break waiting;
        }
        tokio::task::yield_now().await;
    };
    assert_eq!(queue.cancel_waiting_in(&api.id, "its space was stopped"), 1);
    for entry in &pass {
        queue.admit_oneshot(&entry.id);
    }
    assert!(matches!(stopped.frame().await, AdmissionFrame::Stop { .. }));
    assert!(matches!(
        waiting.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
}

#[tokio::test]
async fn a_command_asking_once_its_space_removal_began_is_cancelled() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    (fixture.recorded.removing.lock().unwrap()).insert(workspace.id.clone());
    for now in [false, true] {
        let mut wrapper = admit(&fixture, &workspace, now).await;
        let stop = AdmissionFrame::Stop {
            reason: "its space was removed".into(),
        };
        assert_eq!(wrapper.frame().await, stop);
    }
}

#[tokio::test]
async fn a_command_asking_once_its_space_record_went_is_cancelled() {
    let fixture = fixture().await;
    let repository = fixture.repository().await;
    // Read before its record went, so the request finds it.
    let path = fixture.root.path().join("api");
    let workspace =
        shoal_protocol::test_support::workspace("api", repository.id.as_str(), "api", &path);
    let space = shoal_protocol::model::Space::from(workspace.clone());
    fixture.recorded.spaces.lock().unwrap().push(space);
    let mut wrapper = admit(&fixture, &workspace, false).await;
    let stop = AdmissionFrame::Stop {
        reason: "its space was removed".into(),
    };
    assert_eq!(wrapper.frame().await, stop);
}

#[tokio::test]
async fn a_stop_of_every_space_reaches_one_where_only_a_command_waits() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    // A suspended queue admits nothing, so the command waits.
    fixture.agents.suspend_queue(true).await;
    let _waiting = admit(&fixture, &workspace, false).await;
    let queue = fixture.agents.agent_queue();
    while queue.waiting_oneshots().is_empty() {
        tokio::task::yield_now().await;
    }
    let cancel = crate::protocol::QueuedLaunches::Cancel;
    let targets = (fixture.agents.stop_targets(&*fixture.daemon, cancel))
        .await
        .unwrap();
    assert!(targets.iter().any(|target| target.id == workspace.id));
}

/// Record the running command `id` in `workspace`, whose wrapper is the
/// process `pid`.
async fn command_execution(fixture: &Fixture, workspace: &Workspace, id: &str, pid: u32) {
    let mut execution = shoal_protocol::test_support::execution(id, workspace.id.as_str());
    let wrapper = serde_json::json!({"pid": pid, "birth": "b"});
    execution.wrapper = Some(serde_json::from_value(wrapper).unwrap());
    (fixture.agents.store)
        .write(move |tx| seeds::execution(tx, &execution))
        .await
        .unwrap();
}

#[tokio::test]
async fn only_its_own_wrapper_admits_a_command_as_running() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    command_execution(&fixture, &workspace, "own", std::process::id()).await;
    command_execution(&fixture, &workspace, "other", 1).await;
    let running = |execution: &str| AdmitAs::Running {
        execution: execution.into(),
        jobs_at_start: None,
        so_far: None,
        first_run: None,
    };
    let (refused, _) = request(
        &fixture,
        &workspace,
        test_command(),
        false,
        running("other"),
    )
    .await;
    assert!(
        matches!(refused.body, Body::Error { .. }),
        "{:?}",
        refused.body
    );
    let (response, mut wrapper) =
        request(&fixture, &workspace, test_command(), false, running("own")).await;
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
}

#[tokio::test]
async fn a_restarted_daemon_counts_a_running_command_at_its_earlier_start_jobs() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    // No tool reaches it now, as when its repository dropped the xcode
    // preset after it started.
    let command = CommandKey::Argv(vec!["scripts/test.sh".into()]);
    for report in ["first", "second"] {
        let mut wrapper = admit_command_key(&fixture, &workspace, command.clone(), true).await;
        wrapper.frame().await;
        wrapper.end(reported_run(report, 3 * GIB)).await;
    }
    command_execution(&fixture, &workspace, "own", std::process::id()).await;
    let running = AdmitAs::Running {
        execution: "own".into(),
        jobs_at_start: Some(8),
        so_far: None,
        first_run: None,
    };
    let (response, mut wrapper) = request(&fixture, &workspace, command, false, running).await;
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted {
            jobs_at_start: Some(8),
            ..
        }
    ));
    let controlled = fixture.agents.agent_queue.controlled_runs();
    let at_start: Vec<_> = controlled.iter().map(|(_, run)| run.at_start).collect();
    assert_eq!(at_start, [8]);
}

/// A build's memory in each step: it peaks at 8 GiB while it compiles,
/// then runs its tests at 1 GiB.
const BUILD: [u64; 10] = [1, 2, 8, 8, 8, 1, 1, 1, 1, 1];

/// The curve of the build's first `steps` steps, as its wrapper records it.
fn build_so_far(steps: usize) -> Recording {
    let mut recording = Recording::new(READ_STEP);
    for (step, memory) in BUILD.into_iter().enumerate().take(steps) {
        recording.record(Reading {
            at: READ_STEP * u32::try_from(step).unwrap(),
            memory: memory * GIB,
            cpu: None,
            concurrency: None,
            programs: Programs::new(),
            fifo: shoal_curves::FifoUse::Unknown,
        });
    }
    recording
}

/// A whole run of the build, reported as `report`.
fn build_run(report: &str) -> RunReport {
    let RunReport::Ran {
        report,
        duration_ms,
        end,
        succeeded,
        oom_killed,
        ..
    } = reported_run(report, 8 * GIB)
    else {
        unreachable!("a reported run is one that ran")
    };
    RunReport::Ran {
        report,
        peak: ByteCount(8 * GIB),
        duration_ms,
        end,
        succeeded,
        oom_killed,
        curve: build_so_far(BUILD.len()).curve(),
    }
}

#[tokio::test]
async fn a_restarted_daemon_predicts_a_running_command_from_the_curve_its_wrapper_sends() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    let command = CommandKey::Argv(vec!["scripts/build.sh".into()]);
    for report in ["first", "second", "third"] {
        let mut wrapper = admit_command_key(&fixture, &workspace, command.clone(), true).await;
        wrapper.frame().await;
        wrapper.end(build_run(report)).await;
    }
    // A daemon restart while the build runs its tests.
    command_execution(&fixture, &workspace, "own", std::process::id()).await;
    let running = AdmitAs::Running {
        execution: "own".into(),
        jobs_at_start: None,
        so_far: Some(build_so_far(8)),
        first_run: None,
    };
    let (response, mut wrapper) =
        request(&fixture, &workspace, command.clone(), false, running).await;
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
    let [running] = (fixture.agents.agent_queue.running_measured())
        .try_into()
        .ok()
        .unwrap();
    assert_eq!(running.expected, GIB + running.margin, "its tests' need");
    wrapper.end(build_run("fourth")).await;
    let since = shoal_protocol::time::UnixTime::from_seconds(0);
    let recorded = runs_since(&fixture.agents.store.state(), since).unwrap();
    let fourth = recorded.last().map(|run| &run.usage);
    let kept = fourth.map(|run| (run.shortfall, run.request.clone()));
    assert_eq!(
        kept,
        Some((Some(0), Some("own".into()))),
        "the predicted run's shortfall"
    );
}

#[tokio::test]
async fn a_command_s_registered_execution_takes_its_place_in_the_oom_scores() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    let mut wrapper = admit(&fixture, &workspace, true).await;
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
    let registered = RunReport::Registered {
        execution: "run".into(),
    };
    protocol::write(&mut wrapper.writer, &registered)
        .await
        .unwrap();
    let queue = &fixture.agents.agent_queue;
    let id = queue.running_measured()[0].id.clone();
    let execution = crate::queue::state::RunProcesses::Execution("run".into());
    while queue.measured_processes(&id) != Some(execution.clone()) {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn a_command_run_again_after_a_stop_waits_ahead_of_work_that_arrived_since() {
    let fixture = fixture().await;
    let workspace = fixture.workspace("api").await;
    let mut stopped = admit(&fixture, &workspace, true).await;
    assert!(matches!(
        stopped.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
    let registered = RunReport::Registered {
        execution: "stopped".into(),
    };
    protocol::write(&mut stopped.writer, &registered)
        .await
        .unwrap();
    let queue = &fixture.agents.agent_queue;
    let id = queue.running_measured()[0].id.clone();
    while queue.measured_processes(&id).is_none() {
        tokio::task::yield_now().await;
    }
    // A suspended queue admits nothing, so both commands wait.
    fixture.agents.suspend_queue(true).await;
    let lint = CommandKey::Named("lint".into());
    let later = admit_command_key(&fixture, &workspace, lint, false).await;
    let stop = CommandStop::Displaced { by: None };
    assert!(queue.stop_measured(&id, stop, "higher-ranked work"));
    assert!(matches!(stopped.frame().await, AdmissionFrame::Stop { .. }));
    stopped.end(stopped_run(GIB)).await;

    let after_stop = AdmitAs::AfterStop {
        stopped: Some("stopped".into()),
        first_run: None,
    };
    let (response, again) = request(&fixture, &workspace, test_command(), false, after_stop).await;
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);

    let daemon = &*fixture.daemon;
    let entries = loop {
        let entries = fixture.agents.queue_entries(daemon).await.unwrap();
        if entries.len() == 2 {
            break entries;
        }
        tokio::task::yield_now().await;
    };
    let commands: Vec<_> = (entries.iter())
        .map(|entry| entry.command.as_deref())
        .collect();
    assert_eq!(commands, [Some("test"), Some("lint")]);
    drop((later, again));
}

#[tokio::test]
async fn a_command_a_restarted_daemon_does_not_know_waits_by_when_it_first_asked() {
    let unknown_run = AdmitAs::AfterStop {
        stopped: Some("before the restart".into()),
        first_run: None,
    };
    for admit_as in [AdmitAs::New, unknown_run] {
        let fixture = fixture().await;
        let workspace = fixture.workspace("api").await;
        // A suspended queue admits nothing, so both commands wait.
        fixture.agents.suspend_queue(true).await;
        let lint = CommandKey::Named("lint".into());
        let newer = admit_command_key(&fixture, &workspace, lint, false).await;
        let asked = (admit_as, Some(UnixTime::from_seconds(1)));
        let (response, older) =
            request_arrived(&fixture, &workspace, test_command(), false, asked).await;
        assert!(matches!(response.body, Body::Ok), "{:?}", response.body);

        let entries = fixture.agents.queue_entries(&*fixture.daemon).await;
        let commands: Vec<_> = (entries.unwrap().iter())
            .map(|entry| entry.command.clone())
            .collect();
        assert_eq!(commands, [Some("test".into()), Some("lint".into())]);
        drop((newer, older));
    }
}

#[tokio::test]
async fn a_command_whose_entry_never_pauses_runs_unpausable() {
    let config = "[commands]\ntest = { cmd = [\"cargo\", \"test\"], pause = false }\n\
        [machine.overload.disk]\nenabled = false";
    let fixture = Fixture::with_config(config).await;
    let workspace = fixture.workspace("api").await;
    let mut wrapper = admit(&fixture, &workspace, false).await;
    assert!(matches!(
        wrapper.frame().await,
        AdmissionFrame::Admitted { .. }
    ));
    let queue = &fixture.agents.agent_queue;
    let running = queue.running_measured();
    let [run] = running.as_slice() else {
        panic!("{} runs admitted, not one", running.len());
    };

    let hold = queue.measured_hold(&run.id);

    assert_eq!(hold.map(|hold| hold.pausable), Some(false));
}

#[test]
fn a_daemon_that_missed_a_command_s_start_counts_its_cpu_from_its_first_report() {
    let mut new = super::ReportedCpu::new(false);
    let mut missed = super::ReportedCpu::new(true);
    assert!(new.used(Some(60_000), false).is_some());
    assert_eq!(missed.used(Some(60_000), false), None);
    let Some(shoal_curves::Cpu::Counted { used, .. }) = missed.used(Some(61_000), false) else {
        panic!("the CPU since its first report counts");
    };
    assert_eq!(used, std::time::Duration::from_secs(1));
}

mod cache_needs;
mod command_waits;
mod exclusive_caches;
mod measured_actions;
