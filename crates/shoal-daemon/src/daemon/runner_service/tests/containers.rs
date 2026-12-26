//! A CI job whose steps run in containers without `shoal`, which runs in
//! its task space without a worktree.
use shoal_core::test_support::stalls::guard;
use std::{collections::HashSet, time::Duration};

use serde_json::json;
use shoal_protocol::{resources::ResourceLease, space_names::SpaceSelector};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::{
    Fixture, LAUNCHED, LAUNCHED_WRAPPERS, admit_and_claim, admitted_jobs, claim_job,
    finish_ended_jobs, fixture_inheriting, logged_stops, refresh_waiting_jobs,
};
use crate::{
    daemon::{Manager, executions::ExecutionKind, runner_service::JobStop},
    model::SpaceTask,
    protocol::QueuedLaunches,
};

/// A rootless Docker API on a socket of its own, which lists no
/// containers.
struct Runtime {
    _dir: tempfile::TempDir,
    socket: std::path::PathBuf,
    environment: shoal_core::env::Environment,
}

impl Runtime {
    fn serve() -> Self {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let socket = dir.path().join("docker.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(answer(stream));
            }
        });
        let host = format!("unix://{}", socket.display());
        Self {
            _dir: dir,
            socket,
            environment: [("DOCKER_HOST", host)].into_iter().collect(),
        }
    }
}

/// Answer the one request `stream` sends, if any: the check that the
/// socket is reachable sends none.
async fn answer(mut stream: tokio::net::UnixStream) {
    let mut request = Vec::new();
    let mut buffer = [0; 1024];
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(read) => request.extend_from_slice(&buffer[..read]),
        }
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    let path = request.split_whitespace().nth(1).unwrap_or_default();
    let (status, body) = if path == "/_ping" {
        (200, "OK")
    } else if path == "/info" {
        (200, r#"{"SecurityOptions": ["name=rootless"]}"#)
    } else if path.starts_with("/containers/json") {
        (200, "[]")
    } else {
        (404, r#"{"message": "no such object"}"#)
    };
    let response = format!(
        "HTTP/1.1 {status} Answer\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

/// Run 3's job 7, which asks for Docker alone, on a runner with the runner
/// settings `runner`.
async fn docker_job(runtime: &Runtime, runner: &str) -> Fixture {
    let job = json!({"handle": "h3", "id": 7, "run_id": 3, "name": "rust", "runs_on": ["docker"], "status": "waiting"});
    let settings = format!("{runner}[machine.containers]\nruntime = \"docker\"\n");
    fixture_inheriting(vec![job], &settings, runtime.environment.clone()).await
}

#[tokio::test]
async fn a_docker_job_runs_in_its_task_space_through_a_restart_until_it_ends() {
    let runtime = Runtime::serve();
    let fixture = docker_job(&runtime, "").await;
    let manager = &fixture.manager;

    admit_and_claim(manager).await;
    let claimed = manager.runner.claimed_jobs().await.unwrap();
    assert_eq!(claimed.len(), 1);
    let space = claimed[0].space_id.clone();
    let selector = SpaceSelector::id(&space);
    let shown = manager.spaces.space_with_task(&selector).await.unwrap();
    assert_eq!(
        (shown.task(), shown.hidden),
        (Some(SpaceTask::CiJob), false)
    );
    assert!(manager.spaces.workspace_by_id(&space).await.is_err());
    let workspaces = manager.repositories.repository(&fixture.repository).await;
    let workspaces = workspaces.unwrap().workspaces_dir;
    assert!(!workspaces.join("ci-rust-7").exists(), "{workspaces:?}");

    let (command, started) = LAUNCHED.lock().unwrap().remove(&space).unwrap();
    let directory = manager.runner.job_directory(&claimed[0].id);
    assert_eq!(started.plan.space.path, directory);
    let processes_in = manager.agents.space_directory(&**manager, &shown).await;
    assert_eq!(processes_in.unwrap(), directory);
    let argv: Vec<_> = (command.argv.iter())
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(
        argv.windows(2)
            .any(|pair| pair[0] == "--label" && pair[1].starts_with("docker:docker://")),
        "{argv:?}"
    );

    // A restart's sweep keeps the space a claimed job runs in.
    (manager.spaces.remove_leftover_tasks(HashSet::new()))
        .await
        .unwrap();
    finish_ended_jobs(manager).await;
    assert!(manager.spaces.space_with_task(&selector).await.is_ok());

    manager
        .agents
        .finish_execution(
            &**manager,
            started.plan.id.clone(),
            ExecutionKind::Command,
            Some(0),
        )
        .await
        .unwrap();
    finish_ended_jobs(manager).await;
    assert!(manager.spaces.space_with_task(&selector).await.is_err());
    assert!(manager.runner.claimed_jobs().await.unwrap().is_empty());
    assert!(!directory.exists());
}

#[tokio::test]
async fn stopping_a_docker_jobs_task_space_cancels_its_run() {
    let runtime = Runtime::serve();
    let fixture = docker_job(&runtime, "").await;
    let manager = &fixture.manager;
    admit_and_claim(manager).await;
    let claimed = manager.runner.claimed_jobs().await.unwrap();
    LAUNCHED.lock().unwrap().remove(&claimed[0].space_id);

    let stopped = manager
        .agents
        .stop_space_manually(
            &**manager,
            &SpaceSelector::id(&claimed[0].space_id),
            false,
            QueuedLaunches::Cancel,
        )
        .await
        .unwrap();
    assert!(
        stopped
            .cancelled_run
            .is_some_and(|run| run.ends_with("/team/repo/actions/runs/3"))
    );
    assert_eq!(logged_stops(manager), [JobStop::Stop]);
}

#[tokio::test]
async fn a_docker_job_paused_after_taking_its_permit_waits_without_it() {
    let runtime = Runtime::serve();
    let fixture = docker_job(&runtime, "permit = \"builds\"\n[resources.builds]\n").await;
    let manager = &fixture.manager;
    refresh_waiting_jobs(manager).await;
    manager.agents.dispatch_queue(&**manager).await.unwrap();
    let admitted = admitted_jobs(manager).await;

    // The claim takes its permit, then waits for the admission gate the
    // pause wins.
    let gate = manager.agents.claim_admission().await.unwrap();
    let (claiming, entry) = (manager.clone(), admitted[0].clone());
    let claim = tokio::spawn(async move { claim_job(&claiming, &entry).await });
    let held = async {
        while permits(manager).await.is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    guard("the held permit", held).await;
    let (_, stop) = manager.agents.pause().await.unwrap();
    drop(gate);
    claim.await.unwrap();

    assert!(manager.runner.claimed_jobs().await.unwrap().is_empty());
    let space = admitted[0].space_id.clone().unwrap();
    let waiting = (manager.spaces.space_with_task(&SpaceSelector::id(&space)))
        .await
        .unwrap();
    assert!(waiting.hidden);
    let permits = permits(manager).await;
    assert!(permits.is_empty(), "{permits:?}");
    // An unpause waits for the pause's stop.
    let stop = stop.unwrap();
    (manager.agents).stop_for_pause(&**manager, stop).await;
    manager.agents.unpause(&**manager).await.unwrap();
}

/// The resource leases every space holds.
async fn permits(manager: &Manager) -> Vec<ResourceLease> {
    manager.leases.list_resources(manager, None).await.unwrap()
}

#[tokio::test]
async fn a_docker_jobs_task_space_outlasts_its_entry_while_its_claim_runs() {
    let runtime = Runtime::serve();
    let fixture = docker_job(&runtime, "").await;
    let manager = &fixture.manager;
    refresh_waiting_jobs(manager).await;
    manager.agents.dispatch_queue(&**manager).await.unwrap();
    let admitted = admitted_jobs(manager).await;

    // The claim records itself, then waits for the admission gate while the
    // job's entry leaves the queue, as when the runner is turned off.
    let gate = manager.agents.claim_admission().await.unwrap();
    let (claiming, entry) = (manager.clone(), admitted[0].clone());
    let claim = tokio::spawn(async move { claim_job(&claiming, &entry).await });
    let recorded = async {
        while manager.runner.claimed_jobs().await.unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    guard("the claimed job's record", recorded).await;
    (manager.runner.forget_job_entries(&fixture.repository))
        .await
        .unwrap();

    let space = admitted[0].space_id.clone().unwrap();
    let selector = SpaceSelector::id(&space);
    assert!(manager.spaces.space_with_task(&selector).await.is_ok());
    let claimed = manager.runner.claimed_jobs().await.unwrap();
    assert_eq!(claimed[0].space_id, space);
    drop(gate);
    claim.await.unwrap();
    LAUNCHED.lock().unwrap().remove(&space);
}

/// The runner reaches the runtime through the socket its wrapper serves,
/// while the wrapper and the job's record keep the runtime's own socket,
/// which removals list the job's containers on.
#[tokio::test]
async fn a_docker_job_s_runner_reaches_its_runtime_through_its_wrapper() {
    let runtime = Runtime::serve();
    let fixture = docker_job(&runtime, "").await;
    let manager = &fixture.manager;
    admit_and_claim(manager).await;
    let claimed = manager.runner.claimed_jobs().await.unwrap();
    let space = claimed[0].space_id.clone();
    let (command, _) = LAUNCHED.lock().unwrap().remove(&space).unwrap();
    let wrapper = LAUNCHED_WRAPPERS.lock().unwrap().remove(&space).unwrap();

    let socket = manager
        .runner
        .job_directory(&claimed[0].id)
        .join("engine.sock");
    let argv: Vec<_> = (command.argv.iter())
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let served = format!("DOCKER_HOST=unix://{}", socket.display());
    assert!(argv.contains(&served), "{argv:?}");
    let engine = shoal_runner::daemon::JobEngine {
        socket,
        upstream: runtime.socket.clone(),
    };
    assert_eq!(wrapper.engine, Some(engine));
    let recorded = manager.runner.container_job_hosts().running;
    let own = format!("unix://{}", runtime.socket.display());
    assert_eq!(recorded, std::collections::BTreeSet::from([own]));
}
