use std::sync::{Arc, Mutex};

use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::CommandKey;

use super::super::{Measured, MeasuredKind};
use super::*;
use crate::queue::concurrency::PerJob;

const GIB: u64 = 1 << 30;

/// Its jobs cost a GiB each.
fn controlled_command(
    queue: &AgentQueue,
    known: JobserverKnown,
) -> (OneShotAdmission<'_>, Arc<Mutex<Vec<u32>>>) {
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("build".into())),
        estimate: None,
        per_job: Some(PerJob::flat(GIB, 0, 0)),
        needs: Default::default(),
        exclusive: Vec::new(),
    };
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured, false, |_| {});
    let granted = Arc::new(Mutex::new(Vec::new()));
    let recorded = granted.clone();
    admission.grants_with(known, move |tokens| recorded.lock().unwrap().push(tokens));
    (admission, granted)
}

#[test]
fn a_controlled_command_waits_at_one_job_and_runs_at_the_jobs_granted() {
    let queue = AgentQueue::default();
    let (admission, granted) = controlled_command(&queue, JobserverKnown::Offered);
    let [waiting] = queue.waiting_oneshots().try_into().ok().unwrap();
    assert_eq!(waiting.weight, Some(GIB));
    admission.admit_now();
    assert!(admission.tokens(Tokens::default()), "it would run more");
    assert!(
        !admission.tokens(Tokens::default()),
        "its pass is asked for"
    );
    queue.grant_jobs(&[(Build::Run(admission.id()), 2)]);
    assert_eq!(*granted.lock().unwrap(), [2]);
    let [running] = queue.running_measured().try_into().ok().unwrap();
    assert_eq!(running.expected, 3 * GIB);
    let [(id, controlled)] = queue.controlled_runs().try_into().ok().unwrap();
    assert_eq!(id, Build::Run(admission.id()));
    assert_eq!(controlled.young_jobs, 2);
}

#[test]
fn a_running_command_counts_whole_until_its_wrapper_reports_a_jobserver() {
    let queue = AgentQueue::default();
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("build".into())),
        estimate: None,
        per_job: Some(PerJob::flat(GIB, 0, 0)),
        needs: Default::default(),
        exclusive: Vec::new(),
    };
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured, false, |_| {});
    admission.grants_with(JobserverKnown::OnceReported, |_| {});
    admission.admit_now();
    assert_eq!(
        queue.running_measured()[0].expected,
        0,
        "no estimate, no jobs"
    );
    assert!(queue.controlled_runs().is_empty());
    admission.tokens(Tokens::default());
    assert_eq!(queue.running_measured()[0].expected, GIB);
}

#[test]
fn a_grant_cut_before_the_first_report_stays_cut() {
    let queue = AgentQueue::default();
    let (admission, _) = controlled_command(&queue, JobserverKnown::Offered);
    admission.admit_now();
    queue.grant_jobs(&[(Build::Run(admission.id()), 1)]);
    queue.grant_jobs(&[(Build::Run(admission.id()), 0)]);
    let late = Tokens {
        granted: 0,
        circulating: 1,
        idle: 0,
    };
    admission.tokens(late);
    let [(_, controlled)] = queue.controlled_runs().try_into().ok().unwrap();
    assert_eq!(controlled.granted, 0);
}

#[test]
fn a_command_admitted_again_takes_up_the_grant_its_wrapper_follows() {
    let queue = AgentQueue::default();
    let (admission, _) = controlled_command(&queue, JobserverKnown::OnceReported);
    admission.admit_now();
    // An earlier daemon cut its grant to 3, and one token has yet to
    // come back.
    let tokens = Tokens {
        granted: 3,
        circulating: 4,
        idle: 1,
    };
    assert!(!admission.tokens(tokens), "a token waits in its fifo");
    let [(_, controlled)] = queue.controlled_runs().try_into().ok().unwrap();
    assert_eq!(controlled.granted, 3);
}

#[test]
fn tokens_beyond_a_cut_grant_stay_young_until_they_come_back() {
    let queue = AgentQueue::default();
    let (admission, _) = controlled_command(&queue, JobserverKnown::Offered);
    admission.admit_now();
    queue.grant_jobs(&[(Build::Run(admission.id()), 4)]);
    let held = |granted, circulating| Tokens {
        granted,
        circulating,
        idle: 0,
    };
    admission.tokens(held(4, 4));
    queue.grant_jobs(&[(Build::Run(admission.id()), 1)]);
    let young = |queue: &AgentQueue| queue.controlled_runs()[0].1.young_jobs;
    assert_eq!(young(&queue), 4, "every job still runs");
    admission.tokens(held(1, 2));
    assert_eq!(young(&queue), 2);
}

#[test]
fn a_command_admitted_again_counts_its_tokens_as_young() {
    let queue = AgentQueue::default();
    let (admission, _) = controlled_command(&queue, JobserverKnown::OnceReported);
    admission.admit_now();
    let tokens = Tokens {
        granted: 3,
        circulating: 4,
        idle: 0,
    };
    admission.tokens(tokens);
    assert_eq!(queue.controlled_runs()[0].1.young_jobs, 4);
}

#[test]
fn a_warning_begins_only_at_the_first_pass_past_it() {
    let queue = AgentQueue::default();
    assert_eq!(queue.memory_reading(true), Memory::Healthy);
    assert_eq!(queue.memory_reading(false), Memory::Warning { began: true });
    assert_eq!(
        queue.memory_reading(false),
        Memory::Warning { began: false }
    );
    assert_eq!(queue.memory_reading(true), Memory::Healthy);
    assert_eq!(queue.memory_reading(false), Memory::Warning { began: true });
}

/// A CI job in the space `job` whose jobs cost a GiB each, holding a GiB.
fn job_run() -> JobRun {
    JobRun {
        per_job: PerJob::flat(GIB, 0, 0),
        using: GIB,
        ends_in: None,
    }
}

#[test]
fn a_ci_job_runs_at_the_jobs_granted_and_reports_its_tokens() {
    let queue = AgentQueue::default();
    let space = SpaceId::from("job");
    let granted = Arc::new(Mutex::new(Vec::new()));
    let recorded = granted.clone();
    queue.run_job(&space, JobserverKnown::Offered, move |tokens| {
        recorded.lock().unwrap().push(tokens);
    });
    assert!(queue.controls_jobs());
    queue.grant_jobs(&[(Build::Job(space.clone()), 2)]);
    assert_eq!(*granted.lock().unwrap(), [2]);
    let held = Tokens {
        granted: 2,
        circulating: 2,
        idle: 0,
    };
    assert!(queue.job_tokens(&space, held), "every token is held");
    let controlled = queue.controlled_job(&space, job_run()).unwrap();
    assert_eq!((controlled.granted, controlled.expected()), (2, 3 * GIB));
    let tokens = queue.job_reported_tokens(&space);
    assert_eq!(tokens.map(Tokens::jobs), Some(3));
    queue.job_ended(&space);
    assert_eq!(queue.controlled_job(&space, job_run()), None);
    assert!(!queue.controls_jobs());
}

#[test]
fn a_ci_job_reattached_takes_up_the_grant_its_wrapper_follows() {
    let queue = AgentQueue::default();
    let space = SpaceId::from("job");
    queue.run_job(&space, JobserverKnown::OnceReported, |_| {});
    let tokens = Tokens {
        granted: 3,
        circulating: 3,
        idle: 1,
    };
    assert!(
        !queue.job_tokens(&space, tokens),
        "a token waits in its fifo"
    );
    let controlled = queue.controlled_job(&space, job_run()).unwrap();
    assert_eq!(controlled.granted, 3);
}

#[test]
fn a_command_without_a_jobserver_runs_at_the_jobs_granted_as_it_started() {
    let queue = AgentQueue::default();
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Argv(vec!["xcodebuild".into()])),
        estimate: None,
        per_job: Some(PerJob::flat(GIB, 0, 0)),
        needs: Default::default(),
        exclusive: Vec::new(),
    };
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured, false, |_| {});
    admission.takes_concurrency(None);
    let [(id, _)] = queue.starting_runs().try_into().ok().unwrap();
    assert_eq!(id, admission.id());
    queue.grant_at_start(&[(admission.id(), 3)]);
    admission.admit_now();
    assert_eq!(admission.jobs_at_start(), Some(3));
    assert!(queue.starting_runs().is_empty(), "it starts once");
    let [(_, controlled)] = queue.controlled_runs().try_into().ok().unwrap();
    assert_eq!((controlled.jobserver, controlled.at_start), (false, 3));
    let [running] = queue.running_measured().try_into().ok().unwrap();
    assert_eq!(running.expected, 3 * GIB);
}

/// A command estimated at 22.1 GiB, 15 of it margin, as one on desktop on
/// 16 December, whose runs fit a 4 GiB overhead and a GiB a job up to
/// eight jobs with half a GiB of margin a job.
fn fitted_command(queue: &AgentQueue) -> (OneShotAdmission<'_>, Arc<Mutex<Vec<u32>>>) {
    use shoal_daemon_base::run_usage::{JobModel, Jobs, RecordedJobCost};
    use shoal_protocol::runs::{Estimate, EstimateSource, Margin};
    let estimate = Estimate {
        memory: 22 * GIB + GIB / 10,
        source: EstimateSource::Own,
        margin: Some(Margin {
            memory: 15 * GIB,
            errors: EstimateSource::Own,
        }),
        duration: None,
    };
    let jobs = Jobs {
        job_cost: Some(RecordedJobCost {
            bytes: 3 * GIB,
            source: EstimateSource::Own,
        }),
        reads_fifo: None,
        model: Some(JobModel {
            base: 4 * GIB,
            per_job: GIB,
            fitted_jobs: 8,
            margin_per_job: GIB / 2,
            errors: EstimateSource::Own,
            floors: Default::default(),
        }),
        prediction: None,
    };
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("test".into())),
        estimate: Some(estimate),
        per_job: Some(PerJob::of(&estimate, jobs, 16)),
        needs: Default::default(),
        exclusive: Vec::new(),
    };
    let repository: RepositoryId = "repo".into();
    let admission = queue.request_measured(&repository, None, measured, false, |_| {});
    let granted = Arc::new(Mutex::new(Vec::new()));
    let recorded = granted.clone();
    admission.grants_with(JobserverKnown::Offered, move |tokens| {
        recorded.lock().unwrap().push(tokens)
    });
    (admission, granted)
}

#[test]
fn a_fitted_command_waits_runs_and_records_by_its_jobs_and_their_margin() {
    let queue = AgentQueue::default();
    let (admission, _) = fitted_command(&queue);

    let [waiting] = queue.waiting_oneshots().try_into().ok().unwrap();
    assert_eq!(waiting.weight, Some(5 * GIB + GIB / 2));
    assert_eq!(
        waiting.footprint.map(|footprint| footprint.whole),
        Some(5 * GIB + GIB / 2),
        "not its 22.1 GiB estimate"
    );

    admission.admit_now();
    admission.tokens(Tokens::default());
    queue.grant_jobs(&[(Build::Run(admission.id()), 2)]);

    let [running] = queue.running_measured().try_into().ok().unwrap();
    assert_eq!(
        (running.expected, running.margin),
        (8 * GIB + GIB / 2, GIB + GIB / 2)
    );
    let [admitted] = queue.admitted_oneshots().try_into().ok().unwrap();
    assert_eq!(admitted.margin, GIB + GIB / 2);
    assert_eq!(
        admission.kept().estimate_at(Some(3)),
        Some(8 * GIB + GIB / 2)
    );
    assert_eq!(
        admission.kept().estimate_at(None),
        Some(22 * GIB + GIB / 10)
    );
}
