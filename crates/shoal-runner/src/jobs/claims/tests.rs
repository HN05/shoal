use std::path::{Path, PathBuf};

use super::job_engine;
use crate::daemon::JobEngine;

#[test]
fn a_job_s_api_is_served_in_its_directory_and_forwards_to_the_runtime() {
    let engine = job_engine(Path::new("/state/runner/7"), "unix:///run/docker.sock").unwrap();
    let expected = JobEngine {
        socket: PathBuf::from("/state/runner/7/engine.sock"),
        upstream: PathBuf::from("/run/docker.sock"),
    };
    assert_eq!(engine, expected);
}

#[test]
fn a_runtime_without_a_unix_socket_or_a_socket_path_too_long_refuses_the_job() {
    let tcp = job_engine(Path::new("/state/runner/7"), "tcp://127.0.0.1:2375").unwrap_err();
    assert!(format!("{tcp:#}").contains("no Unix socket"), "{tcp:#}");
    let deep = format!("/{}", "d".repeat(120));
    let long = job_engine(Path::new(&deep), "unix:///run/docker.sock").unwrap_err();
    assert!(
        format!("{long:#}").contains("shorter --state-dir"),
        "{long:#}"
    );
}
