use shoal_core::test_support::stalls::{HANG_LIMIT, guard, guard_within};

use anyhow::Result;
use shoal_protocol::{
    model::HeldBy,
    paths::Paths,
    protocol::{self, Body, Method, Operation, QueueMethod, Request, Response},
    runs::RunEnd,
};
use tokio::{io::BufReader, net::UnixListener};

use super::*;
use crate::{
    execution::curve_reads::CurveReads,
    test_support::{isolated_test, printed},
};
use shoal_curves::Programs;

/// When the wrappers' command first asked.
const ARRIVED: UnixTime = UnixTime::from_seconds(100);

/// The admission a wait for `run` ends with.
async fn wait_admitted(
    paths: &CommandPaths,
    space: &SpaceSelector,
    run: &CommandRun,
    asked: (AdmitAs, UnixTime),
) -> Result<Admission> {
    match Admission::wait(paths, space, run, asked).await? {
        Wait::Admitted(admission) => Ok(admission),
        Wait::Ended(_) => anyhow::bail!("a stop of its space ended the wait"),
    }
}

async fn admit_and_read_end(
    listener: &UnixListener,
) -> Result<(RunReport, tokio::net::UnixStream)> {
    let (stream, _) = listener.accept().await?;
    let mut stream = BufReader::new(stream);
    let request: Request = protocol::read(&mut stream).await?;
    protocol::write(stream.get_mut(), &Response::new(request.id, Body::Ok)).await?;
    protocol::write(
        stream.get_mut(),
        &AdmissionFrame::Admitted {
            jobserver: false,
            tools: Vec::new(),
            jobs_at_start: None,
            cpu_quota: false,
            cache_claim: None,
        },
    )
    .await?;
    loop {
        let ran = protocol::read(&mut stream).await?;
        if matches!(ran, RunReport::Ran { .. }) {
            return Ok((ran, stream.into_inner()));
        }
    }
}

#[tokio::test]
async fn a_run_s_end_the_daemon_did_not_acknowledge_is_sent_again() -> Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = Paths::for_test(temp.path());
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let run = test_run();
    let space = SpaceSelector::id(&"w".into());
    let wrapper = tokio::spawn(async move {
        let paths = CommandPaths::new(paths, None);
        let admission = wait_admitted(&paths, &space, &run, (AdmitAs::New, ARRIVED)).await?;
        admission.runs_as(&"run".into());
        let ran = RunReport::Ran {
            report: "run".into(),
            peak: ByteCount(1),
            duration_ms: 1,
            end: RunEnd::Finished,
            succeeded: true,
            oom_killed: false,
            curve: Default::default(),
        };
        admission.end(ran).await;
        anyhow::Ok(())
    });
    // A daemon that stops before it acknowledges the end.
    let (lost, stream) = guard(
        "the admission and its run's end",
        admit_and_read_end(&listener),
    )
    .await?;
    drop(stream);
    let (again, mut stream) = guard(
        "the admission and its run's end",
        admit_and_read_end(&listener),
    )
    .await?;
    assert_eq!(again, lost);
    protocol::write(&mut stream, &AdmissionFrame::Recorded).await?;
    guard("the wrapper's end", wrapper).await??;
    Ok(())
}

#[tokio::test]
async fn an_admission_under_a_jobserver_puts_in_the_tokens_granted_and_reports_them() -> Result<()>
{
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = Paths::for_test(temp.path());
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let (admitted, mut taken) = tokio::sync::oneshot::channel();
    let wrapper = tokio::spawn({
        let paths = paths.clone();
        async move {
            let paths = CommandPaths::new(paths, None);
            let space = SpaceSelector::id(&"w".into());
            let admission =
                wait_admitted(&paths, &space, &test_run(), (AdmitAs::New, ARRIVED)).await?;
            let _ = admitted.send(admission);
            anyhow::Ok(())
        }
    });
    let (stream, _) = guard("the connection", listener.accept()).await?;
    let mut stream = BufReader::new(stream);
    let request: Request = protocol::read(&mut stream).await?;
    protocol::write(stream.get_mut(), &Response::new(request.id, Body::Ok)).await?;
    let admitted = AdmissionFrame::Admitted {
        jobserver: true,
        tools: Vec::new(),
        jobs_at_start: None,
        cpu_quota: false,
        cache_claim: None,
    };
    protocol::write(stream.get_mut(), &admitted).await?;
    guard("the wrapper's end", wrapper).await??;
    let admission = taken.try_recv()?;
    let jobs = admission.jobs().expect("a jobserver");
    let environment = jobs.environment(&std::process::Command::new("make"), |_| None);
    let flags = environment[0].1.to_string_lossy().into_owned();
    assert!(flags.contains("--jobserver-auth="), "{flags}");
    protocol::write(stream.get_mut(), &AdmissionFrame::Grant { tokens: 2 }).await?;
    let reported: RunReport = guard("the run report", protocol::read(&mut stream)).await?;
    let granted = Tokens {
        granted: 2,
        circulating: 2,
        idle: 2,
    };
    assert_eq!(reported, RunReport::Tokens(granted));
    Ok(())
}

async fn accept_waiting(listener: &UnixListener) -> Result<(AdmitAs, tokio::net::UnixStream)> {
    let (admit_as, mut stream) = accept_request(listener).await?;
    let waiting = AdmissionFrame::Waiting {
        held: Some(HeldBy::Memory {
            needed: 2,
            left: 1,
            whole_machine: false,
        }),
        estimate: None,
    };
    protocol::write(stream.get_mut(), &waiting).await?;
    Ok((admit_as, stream.into_inner()))
}

async fn accept_request(
    listener: &UnixListener,
) -> Result<(AdmitAs, BufReader<tokio::net::UnixStream>)> {
    let (stream, _) = listener.accept().await?;
    let mut stream = BufReader::new(stream);
    let request: Request = protocol::read(&mut stream).await?;
    let Method::Operation(Operation::Queue(QueueMethod::AdmitCommand {
        admit_as,
        arrived_at,
        ..
    })) = request.method
    else {
        anyhow::bail!("not an admission request: {:?}", request.method);
    };
    assert_eq!(arrived_at, Some(ARRIVED), "each request keeps the arrival");
    protocol::write(stream.get_mut(), &Response::new(request.id, Body::Ok)).await?;
    Ok((admit_as, stream))
}

fn admitted_under_jobserver(jobs_at_start: Option<u32>) -> AdmissionFrame {
    AdmissionFrame::Admitted {
        jobserver: true,
        tools: Vec::new(),
        jobs_at_start,
        cpu_quota: false,
        cache_claim: None,
    }
}

async fn reported_tokens(stream: &mut BufReader<tokio::net::UnixStream>) -> Result<Tokens> {
    loop {
        if let RunReport::Tokens(tokens) = protocol::read(stream).await? {
            return Ok(tokens);
        }
    }
}

/// The holder subscribes to the registration beyond the `admitted` receivers it
/// held before.
async fn until_renewal_waits_for_registration(admission: &Admission, admitted: usize) {
    while admission.0.execution.receiver_count() <= admitted {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_daemon_lost_before_the_run_registered_admits_it_again_as_running() -> Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = Paths::for_test(temp.path());
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let (admitted, mut taken) = tokio::sync::oneshot::channel();
    let wrapper = tokio::spawn({
        let paths = paths.clone();
        async move {
            let paths = CommandPaths::new(paths, None);
            let space = SpaceSelector::id(&"w".into());
            let admission =
                wait_admitted(&paths, &space, &test_run(), (AdmitAs::New, ARRIVED)).await?;
            let _ = admitted.send(admission);
            anyhow::Ok(())
        }
    });
    let (_, mut stream) = guard("the wrapper's request", accept_request(&listener)).await?;
    protocol::write(stream.get_mut(), &admitted_under_jobserver(Some(3))).await?;
    guard("the wrapper's end", wrapper).await??;
    let admission = taken.try_recv()?;
    protocol::write(stream.get_mut(), &AdmissionFrame::Grant { tokens: 2 }).await?;
    let granted = guard("the reported tokens", reported_tokens(&mut stream)).await?;
    let admitted = admission.0.execution.receiver_count();
    let mut reads = CurveReads::following(
        Concurrent::default(),
        Some(admission.read_reports()),
        admission.recording(),
    );
    reads.read(Duration::from_secs(1), 7, None, Programs::new());
    // A daemon that restarts before the run registers its execution.
    drop(stream);
    guard(
        "the renewal's wait for registration",
        until_renewal_waits_for_registration(&admission, admitted),
    )
    .await;
    admission.runs_as(&"run".into());
    let (admit_as, mut stream) = guard("the wrapper's request", accept_request(&listener)).await?;
    let AdmitAs::Running {
        execution,
        jobs_at_start,
        so_far: Some(so_far),
        first_run: None,
    } = admit_as
    else {
        panic!("admitted again as {admit_as:?}");
    };
    assert_eq!((execution, jobs_at_start), ("run".into(), Some(3)));
    let curve = so_far.curve();
    let memory = (curve.steps().iter()).map(|step| step.as_ref().map(|step| step.memory));
    assert_eq!(
        memory.collect::<Vec<_>>(),
        [Some(7)],
        "the curve read so far"
    );
    protocol::write(stream.get_mut(), &admitted_under_jobserver(Some(3))).await?;
    assert_eq!(
        guard("the reported tokens", reported_tokens(&mut stream)).await?,
        granted
    );
    Ok(())
}

fn waiting_wrapper(
    paths: Paths,
    run: CommandRun,
    admit_as: AdmitAs,
) -> tokio::task::JoinHandle<Result<()>> {
    tokio::spawn(async move {
        let paths = CommandPaths::new(paths, None);
        let space = SpaceSelector::id(&"w".into());
        wait_admitted(&paths, &space, &run, (admit_as, ARRIVED)).await?;
        Ok(())
    })
}

fn test_run() -> CommandRun {
    CommandRun {
        directory: None,
        key: CommandKey::Named("test".into()),
        configured: None,
        now: false,
    }
}

#[tokio::test]
async fn a_command_waits_again_when_the_daemon_hangs_up_on_its_wait() -> Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = Paths::for_test(temp.path());
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let after_stop = AdmitAs::AfterStop {
        stopped: Some("stopped".into()),
        first_run: Some("first".into()),
    };
    let wrapper = waiting_wrapper(paths, test_run(), after_stop.clone());
    // A daemon that restarts while the command waits.
    let (_, stream) = guard(
        "the waiting wrapper's connection",
        accept_waiting(&listener),
    )
    .await?;
    drop(stream);
    let (admit_as, mut stream) = guard(
        "the waiting wrapper's connection",
        accept_waiting(&listener),
    )
    .await?;
    assert_eq!(admit_as, after_stop);
    protocol::write(
        &mut stream,
        &AdmissionFrame::Admitted {
            jobserver: false,
            tools: Vec::new(),
            jobs_at_start: None,
            cpu_quota: false,
            cache_claim: None,
        },
    )
    .await?;
    guard("the wrapper's end", wrapper).await??;
    Ok(())
}

#[tokio::test]
async fn a_stop_while_the_command_waits_ends_its_wait_with_the_reason() -> Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = Paths::for_test(temp.path());
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let wrapper = waiting_wrapper(paths, test_run(), AdmitAs::New);
    let (_, mut stream) = guard(
        "the waiting wrapper's connection",
        accept_waiting(&listener),
    )
    .await?;
    let stop = AdmissionFrame::Stop {
        reason: "critical memory pressure".into(),
    };
    protocol::write(&mut stream, &stop).await?;
    let error = guard("the wrapper's end", wrapper)
        .await?
        .expect_err("a stop ends the wait");
    assert_eq!(error.to_string(), "critical memory pressure");
    Ok(())
}

#[tokio::test]
async fn a_command_a_stop_of_its_space_ends_as_it_waits_is_kept_with_its_run_for_resume()
-> Result<()> {
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = Paths::for_test(temp.path());
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let wrapper = tokio::spawn(async move {
        let paths = CommandPaths::new(paths, None);
        let space = SpaceSelector::id(&"w".into());
        let Wait::Ended(ended) =
            Admission::wait(&paths, &space, &test_run(), (AdmitAs::New, ARRIVED)).await?
        else {
            anyhow::bail!("the command was admitted");
        };
        let handed = Some("run".into());
        anyhow::Ok(ended.keep(&["cargo".into(), "test".into()], handed).await)
    });
    let (_, stream) = guard(
        "the waiting wrapper's connection",
        accept_waiting(&listener),
    )
    .await?;
    let mut stream = BufReader::new(stream);
    let end = AdmissionFrame::End {
        cause: shoal_protocol::agent_ends::EndCause::Shutdown,
        space: shoal_ids::space_ids::SpaceNumber::new(3),
    };
    protocol::write(stream.get_mut(), &end).await?;

    let reported: RunReport = guard("the command line", protocol::read(&mut stream)).await?;
    let argv = vec!["cargo".to_owned(), "test".to_owned()];
    let run = Some("run".into());
    assert_eq!(reported, RunReport::Stopped { argv, run });
    protocol::write(stream.get_mut(), &AdmissionFrame::Recorded).await?;
    // As a command that ran and its stop ended.
    let ran = guard("the wrapper's end", wrapper).await??;
    assert_eq!(ran, crate::execution::Ran::Kept(143));
    Ok(())
}

#[tokio::test]
async fn a_runner_reports_no_end_of_a_run_the_daemon_ended_with_its_kept_command() -> Result<()> {
    use futures_util::FutureExt as _;
    let temp = tempfile::tempdir_in("/tmp")?;
    let paths = Paths::for_test(temp.path());
    paths.prepare()?;
    let listener = UnixListener::bind(&paths.socket)?;
    let wrapper = crate::execution::tests::Wrapper::at(temp.path(), None);
    let result_file = temp.path().join("run.result");
    let run = ("run".into(), "w".into(), result_file.as_path());
    let command = vec!["cargo".into(), "test".into()];
    // Its future holds the caller across awaits, so it runs here.
    let runner =
        crate::handed_runs::serve(wrapper.caller(), run, command, (test_run(), Some(ARRIVED)));
    let daemon = async {
        let (_, stream) = accept_waiting(&listener).await?;
        let mut stream = BufReader::new(stream);
        let end = AdmissionFrame::End {
            cause: shoal_protocol::agent_ends::EndCause::DaemonStop,
            space: shoal_ids::space_ids::SpaceNumber::new(3),
        };
        protocol::write(stream.get_mut(), &end).await?;
        let reported: RunReport = protocol::read(&mut stream).await?;
        assert!(
            matches!(reported, RunReport::Stopped { run: Some(_), .. }),
            "{reported:?}"
        );
        protocol::write(stream.get_mut(), &AdmissionFrame::Recorded).await?;
        anyhow::Ok(stream)
    };

    let (ran, served) = guard("the runner's end", async { tokio::join!(runner, daemon) }).await;

    assert_eq!(ran?, 143);
    let _stream = served?;
    // A report of the run's end connects before the runner returns.
    assert!(listener.accept().now_or_never().is_none());
    Ok(())
}

#[test]
fn a_kept_command_names_its_cause_and_the_resume_that_lists_it() {
    let cause = shoal_protocol::agent_ends::EndCause::Shutdown;
    assert_eq!(
        crate::execution::pause::kept_command(&cause, shoal_ids::space_ids::SpaceNumber::new(223)),
        "shoal: command stopped: the system is shutting down; shoal resume s223 lists it"
    );
}

#[test]
fn a_run_that_fails_after_a_pause_counts_as_stopped() {
    assert_eq!(stop_reason(None, false, 1), None);
    assert_eq!(stop_reason(None, true, 0), None, "it succeeded");
    // An interrupt after a pause did not exit on its own.
    assert_eq!(stop_reason(None, false, 130), None);
    let failed = stop_reason(None, true, 1).unwrap();
    assert!(failed.contains("pause"), "{failed}");
    assert_eq!(
        stop_reason(Some("memory".into()), true, 1).as_deref(),
        Some("memory")
    );
}

#[test]
fn a_reclaim_updates_the_readings_before_it_reports_its_end() {
    let (using, using_now) = watch::channel(6 << 30);
    let (swapped, swapped_now) = watch::channel(0);
    let (reports, reported) = watch::channel(None);
    let pausing = Pausing {
        paused: watch::channel(None).1,
        using,
        swapped,
        cached: watch::channel(0).0,
        reports,
        cut_short: watch::channel(None).0,
        pauses: Arc::new(AtomicU64::new(3)),
        stops: false,
    };
    let ram = Freed {
        held: 4 << 30,
        swapped: 2 << 30,
        freed: 3 << 30,
        took: Duration::from_secs(3),
    };
    let freed = Settled::of(6 << 30, 1 << 30, ram);
    pausing.reclaimed(freed, (1 << 30, 5 << 30), pausing.pause());
    // A usage report the holder sends from now on carries the reclaim's
    // readings, and the report names the pause it served.
    assert_eq!(*using_now.borrow(), 1 << 30);
    assert_eq!(*swapped_now.borrow(), 5 << 30);
    let expected = PauseReport {
        pause: 3,
        outcome: PauseOutcome::Reclaimed {
            memory: 1 << 30,
            swapped: 5 << 30,
        },
        freed: Some(freed),
    };
    assert_eq!(*reported.borrow(), Some(expected));
}

#[test]
fn a_pause_report_counts_only_for_the_pause_the_run_is_in() {
    let stops = PauseOutcome::Stops {
        reason: "a job".into(),
    };
    let report = PauseReport {
        pause: 4,
        outcome: stops,
        freed: None,
    };
    let current = current_report(Some(report.clone()), Some(4));
    assert_eq!(current.as_ref(), Some(&report));
    // A reconnect counted a pause after it before the holder read it, so
    // the failed reclaim stops nothing the new daemon admitted.
    assert_eq!(current_report(Some(report.clone()), Some(5)), None);
    assert_eq!(current_report(Some(report), None), None, "the run ended");
    assert_eq!(current_report(None, Some(4)), None);
}

#[test]
fn a_pause_a_reconnect_outdated_asks_for_nothing() {
    let asked = PauseRequest {
        reason: "a job".into(),
        pause: 4,
    };
    assert!(!outdated(Some(&asked), 4));
    // A reconnect counted a pause after it, which its thaw follows.
    assert!(outdated(Some(&asked), 5));
    assert!(!outdated(None, 5), "a resume is never outdated");
}

#[test]
fn a_stopped_command_runs_again_however_often_unless_it_left_processes() {
    assert_eq!(AfterStop::after(true), AfterStop::RunsAgain);
    assert_eq!(AfterStop::after(false), AfterStop::LeftProcesses);
}

#[tokio::test]
async fn a_signal_after_listening_ends_the_wait_before_it_is_polled() -> Result<()> {
    let root = tempfile::tempdir_in("/tmp")?;
    let output = guard_within(
        2 * HANG_LIMIT,
        "the isolated signal test",
        isolated_test(
            root.path(),
            "execution::admission::tests::signalled_after_listening_child",
        )
        .output(),
    )
    .await?;
    assert!(output.status.success(), "{}", printed(&output));
    Ok(())
}

#[tokio::test]
#[ignore = "its signal would end the waits of every test in the process"]
async fn signalled_after_listening_child() {
    if std::env::var_os("SHOAL_TEST_HELPER").is_none() {
        return;
    }
    let mut interrupts = Interrupts::listen();
    rustix::process::kill_process(rustix::process::getpid(), rustix::process::Signal::TERM)
        .unwrap();
    assert_eq!(
        guard("the interrupt", interrupts.received()).await,
        "terminated"
    );
}
