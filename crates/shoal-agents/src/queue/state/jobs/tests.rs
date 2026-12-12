use std::sync::{Arc, Mutex};

use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::runs::CommandKey;

use super::super::{Measured, MeasuredKind};
use super::*;
use crate::queue::concurrency::PerJob;

const GIB: u64 = 1 << 30;

/// A command whose jobs cost a GiB each, asking for admission in `queue`,
/// whose grants `granted` records.
fn controlled_command(queue: &AgentQueue) -> (OneShotAdmission<'_>, Arc<Mutex<Vec<u32>>>) {
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("build".into())),
        estimate: None,
        per_job: Some(PerJob {
            job_cost: GIB,
            margin: 0,
            at_least: 0,
        }),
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
fn a_controlled_command_waits_at_one_job_and_runs_at_the_jobs_granted() {
    let queue = AgentQueue::default();
    let (admission, granted) = controlled_command(&queue);
    let [waiting] = queue.waiting_oneshots().try_into().ok().unwrap();
    assert_eq!(waiting.weight, Some(GIB));
    admission.admit_now();
    assert!(admission.tokens(Tokens::default()), "it would run more");
    assert!(
        !admission.tokens(Tokens::default()),
        "its pass is asked for"
    );
    queue.grant_jobs(&[(admission.id(), 2)]);
    assert_eq!(*granted.lock().unwrap(), [2]);
    let [running] = queue.running_measured().try_into().ok().unwrap();
    assert_eq!(running.expected, 3 * GIB);
    let [(id, controlled)] = queue.controlled_runs().try_into().ok().unwrap();
    assert_eq!(id, admission.id());
    assert_eq!(controlled.young_tokens, 2);
}

#[test]
fn a_running_command_counts_whole_until_its_wrapper_reports_a_jobserver() {
    let queue = AgentQueue::default();
    let measured = Measured {
        kind: MeasuredKind::Command(CommandKey::Named("build".into())),
        estimate: None,
        per_job: Some(PerJob {
            job_cost: GIB,
            margin: 0,
            at_least: 0,
        }),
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
fn a_command_admitted_again_takes_up_the_tokens_it_reports() {
    let queue = AgentQueue::default();
    let (admission, _) = controlled_command(&queue);
    admission.admit_now();
    let tokens = Tokens {
        circulating: 4,
        idle: 1,
    };
    assert!(!admission.tokens(tokens), "a token waits in its fifo");
    let [(_, controlled)] = queue.controlled_runs().try_into().ok().unwrap();
    assert_eq!(controlled.granted, 4);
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
