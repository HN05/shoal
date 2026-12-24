use shoal_core::test_support::stalls::guard;
use std::path::PathBuf;

use super::*;

fn job(fifo: &std::path::Path) -> Mode {
    Mode::Detached {
        log: PathBuf::from("log"),
        job: true,
        jobserver: Some(Jobs::at(fifo).unwrap()),
        restores: Vec::new(),
        acp: None,
    }
}

#[tokio::test]
async fn a_job_s_wrapper_reports_its_tokens_at_once_and_after_each_grant() {
    let directory = tempfile::tempdir().unwrap();
    let mode = job(&directory.path().join("tmp").join("shoal-jobserver"));
    let mut tokens = JobTokens::of(&mode).unwrap();
    assert_eq!(
        guard("the reported tokens", tokens.changed()).await,
        Tokens::default()
    );
    tokens.grant(2);
    let granted = Tokens {
        granted: 2,
        circulating: 2,
        idle: 2,
    };
    assert_eq!(
        guard("the reported tokens", tokens.changed()).await,
        granted
    );
    tokens.report_again();
    assert_eq!(
        guard("the reported tokens", tokens.changed()).await,
        granted
    );
}

#[test]
fn a_command_that_runs_no_job_follows_no_jobserver() {
    assert!(JobTokens::of(&Mode::Command).is_none());
}
