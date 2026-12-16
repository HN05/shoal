use super::*;

#[test]
fn a_run_records_its_starts_jobs_while_its_jobserver_runs_fewer() {
    let jobserver = Jobs::create().unwrap();
    let jobs = |concurrent: Concurrent| concurrent.read().0;
    assert_eq!(
        jobs(Concurrent::new(Some(jobserver.clone()), Some(4))),
        Some(4)
    );
    assert_eq!(jobs(Concurrent::new(Some(jobserver), None)), Some(1));
    assert_eq!(jobs(Concurrent::new(None, Some(3))), Some(3));
    assert_eq!(jobs(Concurrent::default()), None);
}

#[test]
fn a_token_no_client_takes_shows_the_fifo_ignored() {
    let jobserver = Jobs::create().unwrap();
    let concurrent = Concurrent::new(Some(jobserver.clone()), None);
    assert_eq!(concurrent.read().1, FifoUse::Unknown, "no token waits yet");
    jobserver.grant(1);
    assert_eq!(concurrent.read().1, FifoUse::Ignored);
    assert_eq!(Concurrent::default().read().1, FifoUse::Unknown);
}
