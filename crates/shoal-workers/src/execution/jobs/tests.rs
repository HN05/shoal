use super::*;

#[test]
fn a_run_records_its_starts_jobs_while_its_jobserver_runs_fewer() {
    let jobserver = Jobs::create().unwrap();
    assert_eq!(
        Concurrent::new(Some(jobserver.clone()), Some(4)).jobs(),
        Some(4)
    );
    assert_eq!(Concurrent::new(Some(jobserver), None).jobs(), Some(1));
    assert_eq!(Concurrent::new(None, Some(3)).jobs(), Some(3));
    assert_eq!(Concurrent::default().jobs(), None);
}
