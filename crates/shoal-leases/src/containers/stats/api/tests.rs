use shoal_core::host_readings::HostReadings;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use shoal_protocol::{
    acquirers::Acquirer,
    containers::{ContainerRuntime, ContainerState},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixListener,
};

use super::*;
use crate::env::Environment;
use shoal_daemon_base::containers::JobContainerHosts;

struct StandIn {
    _dir: tempfile::TempDir,
    environment: Environment,
    asked: Arc<Mutex<Vec<String>>>,
}

impl StandIn {
    fn serve(answers: &[(&str, u16, &str)]) -> Self {
        Self::serve_after(Duration::ZERO, answers)
    }

    fn serve_after(delay: Duration, answers: &[(&str, u16, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("podman.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let answers: HashMap<String, (u16, String)> = (answers.iter())
            .map(|(path, status, body)| (path.to_string(), (*status, body.to_string())))
            .collect();
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let recorded = asked.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                tokio::spawn(answer(stream, delay, answers.clone(), recorded.clone()));
            }
        });
        Self {
            environment: podman_on(&socket),
            _dir: dir,
            asked,
        }
    }

    async fn engine(&self) -> Engine {
        (Engine::reachable(
            ContainerRuntime::Podman,
            &self.environment,
            &HostReadings::fixed(),
        )
        .await)
            .unwrap()
    }

    fn asked(&self) -> Vec<String> {
        let mut asked = self.asked.lock().unwrap().clone();
        asked.sort();
        asked
    }
}

fn podman_on(socket: &Path) -> Environment {
    [("CONTAINER_HOST", format!("unix://{}", socket.display()))]
        .into_iter()
        .collect()
}

/// The check that the socket is reachable sends no request.
async fn answer(
    mut stream: tokio::net::UnixStream,
    delay: Duration,
    answers: HashMap<String, (u16, String)>,
    asked: Arc<Mutex<Vec<String>>>,
) {
    let mut request = Vec::new();
    let mut buffer = [0; 1024];
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        match stream.read(&mut buffer).await.unwrap() {
            0 => return,
            read => request.extend_from_slice(&buffer[..read]),
        }
    }
    let request = String::from_utf8(request).unwrap();
    let path = request.split_whitespace().nth(1).unwrap().to_owned();
    asked.lock().unwrap().push(path.clone());
    if path.contains("/stats") {
        tokio::time::sleep(delay).await;
    }
    let (status, body) = (answers.get(&path).cloned())
        .or_else(|| (path == "/_ping").then(|| (200, "OK".to_owned())))
        .unwrap_or((404, r#"{"message": "no such container"}"#.into()));
    let response = format!(
        "HTTP/1.1 {status} Answer\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await.unwrap();
}

fn project(workspace: &str) -> ContainerProject {
    ContainerProject {
        workspace_id: SpaceId::from(workspace),
        project: format!("shoal-{workspace}"),
        runtime: ContainerRuntime::Podman,
        compose: "compose.yaml".into(),
        state: ContainerState::Running,
        acquirer: Acquirer::User,
        reason: None,
        error: None,
    }
}

const LISTING: &str =
    "/containers/json?filters=%7B%22label%22%3A%5B%22com.docker.compose.project%22%5D%7D";

const LISTED: &str = r#"[
    {"Id": "a1", "Names": ["/shoal-a-db-1"], "Labels": {"com.docker.compose.project": "shoal-a"}},
    {"Id": "a2", "Names": ["/shoal-a-web-1"], "Labels": {"com.docker.compose.project": "shoal-a",
                                                          "com.docker.compose.service": "web"}},
    {"Id": "b1", "Labels": {"com.docker.compose.project": "shoal-b"}},
    {"Id": "o1", "Labels": {"com.docker.compose.project": "other"}}
]"#;

fn sample(cpu: u64, memory: u64) -> String {
    format!(
        r#"{{"cpu_stats": {{"cpu_usage": {{"total_usage": {cpu}}}, "system_cpu_usage": 1000000000, "online_cpus": 1}},
            "precpu_stats": {{"cpu_usage": {{"total_usage": 0}}, "system_cpu_usage": 0}},
            "memory_stats": {{"usage": {memory}}}}}"#
    )
}

fn usage(cpu_percent: f64, memory_bytes: u64) -> ContainerUsage {
    ContainerUsage {
        cpu_percent,
        memory_bytes,
        outlasting_bytes: 0,
    }
}

fn by_workspace(
    read: Vec<(SpaceId, Result<ContainerUsage>)>,
) -> Vec<(String, Result<ContainerUsage, String>)> {
    let mut read: Vec<_> = (read.into_iter())
        .map(|(workspace, usage)| {
            let usage = usage.map_err(|error| format!("{error:#}"));
            (workspace.as_str().to_owned(), usage)
        })
        .collect();
    read.sort_by(|a, b| a.0.cmp(&b.0));
    read
}

#[tokio::test]
async fn each_project_adds_up_the_samples_of_its_own_containers() {
    let a1 = sample(250_000_000, 100);
    let a2 = sample(500_000_000, 50);
    let engine = StandIn::serve(&[
        (LISTING, 200, LISTED),
        ("/containers/a1/stats?stream=false", 200, &a1),
        ("/containers/a2/stats?stream=false", 200, &a2),
    ]);
    // b1 was removed after the listing, perhaps for a container that
    // replaces it, which the listing missed. c has no containers.
    let projects = [project("a"), project("b"), project("c")];
    let read = read(&engine.engine().await, &projects).await;
    assert_eq!(
        by_workspace(read),
        [
            ("a".into(), Ok(usage(75.0, 150))),
            (
                "b".into(),
                Err("container b1 ended while it was read".into())
            ),
            ("c".into(), Ok(ContainerUsage::default())),
        ]
    );
    // On Linux a sample without swap also inspects its container, for its
    // cgroup; b1 has no sample.
    let mut asked = vec!["/_ping".to_owned(), LISTING.to_owned()];
    for id in ["a1", "a2", "b1"] {
        asked.push(format!("/containers/{id}/stats?stream=false"));
    }
    if cfg!(target_os = "linux") {
        asked.extend([
            "/containers/a1/json".to_owned(),
            "/containers/a2/json".to_owned(),
        ]);
    }
    asked.sort();
    assert_eq!(engine.asked(), asked);
}

#[tokio::test]
async fn a_failed_sample_fails_only_its_project() {
    let b1 = sample(0, 10);
    let engine = StandIn::serve(&[
        (LISTING, 200, LISTED),
        (
            "/containers/a1/stats?stream=false",
            500,
            r#"{"message": "cgroup is gone"}"#,
        ),
        ("/containers/a2/stats?stream=false", 200, &b1),
        ("/containers/b1/stats?stream=false", 200, &b1),
    ]);
    let read = by_workspace(read(&engine.engine().await, &[project("a"), project("b")]).await);
    let error = read[0].1.as_ref().unwrap_err();
    assert!(error.contains("cgroup is gone"), "{error}");
    assert_eq!(read[1], ("b".into(), Ok(usage(0.0, 10))));
}

#[tokio::test]
async fn a_failed_listing_fails_every_project() {
    let engine = StandIn::serve(&[(LISTING, 500, r#"{"message": "database is locked"}"#)]);
    let read = by_workspace(read(&engine.engine().await, &[project("a"), project("b")]).await);
    for (_, usage) in read {
        let error = usage.unwrap_err();
        assert!(error.contains("database is locked"), "{error}");
    }
}

#[tokio::test]
async fn a_failed_listing_of_ci_jobs_containers_fails_the_whole_reading() {
    let engine = StandIn::serve(&[(
        "/containers/json?all=true",
        500,
        r#"{"message": "database is locked"}"#,
    )]);
    let hosts = running_on([engine.engine().await.docker_host()]);
    let error = super::super::read_jobs(&hosts, &job_owner()).await;
    let error = format!("{:#}", error.unwrap_err());
    assert!(error.contains("database is locked"), "{error}");
}

#[tokio::test]
async fn a_ci_job_s_runtime_that_does_not_answer_fails_the_whole_reading() {
    let dir = tempfile::tempdir().unwrap();
    let gone = format!("unix://{}", dir.path().join("docker.sock").display());
    let error = super::super::read_jobs(&running_on([gone.clone()]), &job_owner()).await;
    let error = format!("{:#}", error.unwrap_err());
    assert!(error.contains("does not answer"), "{error}");
    // Only ended jobs name it: nothing reads what it runs.
    let ended = JobContainerHosts {
        ended: std::collections::BTreeSet::from([gone]),
        ..JobContainerHosts::default()
    };
    let read = super::super::read_jobs(&ended, &job_owner()).await;
    assert!(read.unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_runtime_slower_than_the_limit_fails_the_whole_reading() {
    let fixture = crate::stand_in::Fixture::new("", "").await;
    let listed = r#"[{"Id": "j1", "State": "running",
        "Labels": {"shoal.space": "job", "shoal.daemon": "/state"}}]"#;
    let one = sample(0, 100);
    // Each sample answers two seconds after it is asked.
    let engine = StandIn::serve_after(
        Duration::from_secs(2),
        &[
            ("/containers/json?all=true", 200, listed),
            ("/containers/j1/stats?stream=false", 200, &one),
        ],
    );
    let hosts = running_on([engine.engine().await.docker_host()]);
    let (leases, owner) = (&fixture.leases, job_owner());
    let read = leases.container_usage(Duration::from_secs(1), &owner, &hosts);
    let error = format!("{:#}", read.await.unwrap_err());
    assert!(error.contains("did not answer within"), "{error}");
    let answered = leases.container_usage(Duration::from_secs(3), &owner, &hosts);
    let answered = by_workspace(answered.await.unwrap());
    assert_eq!(answered, [("job".into(), Ok(usage(0.0, 100)))]);
}

fn running_on(hosts: [String; 1]) -> JobContainerHosts {
    JobContainerHosts {
        running: hosts.into_iter().collect(),
        ..JobContainerHosts::default()
    }
}

fn job_owner() -> shoal_daemon_base::containers::ContainerOwner {
    shoal_daemon_base::containers::ContainerOwner::of_state(Path::new("/state"))
}

#[tokio::test]
async fn a_socket_nothing_serves_is_unreachable() {
    let dir = tempfile::tempdir().unwrap();
    let environment = podman_on(&dir.path().join("podman.sock"));
    let engine = Engine::reachable(
        ContainerRuntime::Podman,
        &environment,
        &HostReadings::fixed(),
    )
    .await;
    assert!(engine.is_none());
}

#[tokio::test(start_paused = true)]
async fn every_container_is_sampled_at_once() {
    // More containers than any batch would take, each answered a second
    // after it is asked, as Docker's second reading comes.
    let ids: Vec<String> = (0..100).map(|n| format!("c{n}")).collect();
    let listed: Vec<String> = (ids.iter())
        .map(|id| {
            format!(r#"{{"Id": "{id}", "Labels": {{"com.docker.compose.project": "shoal-a"}}}}"#)
        })
        .collect();
    let listed = format!("[{}]", listed.join(","));
    let paths: Vec<String> = (ids.iter())
        .map(|id| format!("/containers/{id}/stats?stream=false"))
        .collect();
    let one = sample(10_000_000, 1);
    let mut answers = vec![(LISTING, 200, listed.as_str())];
    answers.extend(paths.iter().map(|path| (path.as_str(), 200, one.as_str())));
    let engine = StandIn::serve_after(Duration::from_secs(1), &answers);
    let engine = engine.engine().await;
    let started = tokio::time::Instant::now();
    let read = by_workspace(read(&engine, &[project("a")]).await);
    let took = started.elapsed();
    assert_eq!(read, [("a".into(), Ok(usage(100.0, 100)))]);
    // One second for every sample together.
    assert!(took < Duration::from_secs(2), "the samples took {took:?}");
}

#[tokio::test(start_paused = true)]
async fn a_socket_that_accepts_but_never_answers_is_unreachable() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("podman.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        let mut accepted = Vec::new();
        loop {
            // Keep each connection open, unanswered.
            accepted.push(listener.accept().await.unwrap().0);
        }
    });
    let engine = Engine::reachable(
        ContainerRuntime::Podman,
        &podman_on(&socket),
        &HostReadings::fixed(),
    )
    .await;
    assert!(engine.is_none());
}

#[tokio::test]
async fn a_seed_step_s_container_is_read_by_its_name() {
    let step = sample(2_000_000_000, 300);
    let engine = StandIn::serve(&[(
        "/containers/shoal-seed-r1/stats?stream=false&one-shot=true",
        200,
        &step,
    )]);
    let engine = engine.engine().await;
    let read = tree_usage(&engine, "shoal-seed-r1").await.unwrap().unwrap();
    assert_eq!(
        (read.memory, read.cpu),
        (300, Duration::from_secs(2)),
        "{read:?}"
    );
    let gone = tree_usage(&engine, "shoal-seed-r2").await.unwrap();
    assert!(gone.is_none(), "{gone:?}");
}

#[tokio::test]
async fn a_container_s_resident_memory_leaves_out_swap_and_inactive_cache() {
    let step = r#"{"cpu_stats": {"cpu_usage": {"total_usage": 0}, "system_cpu_usage": 0},
        "precpu_stats": {"cpu_usage": {"total_usage": 0}, "system_cpu_usage": 0},
        "memory_stats": {"usage": 300, "stats": {"total_inactive_file": 50, "total_swap": 100}}}"#;
    let engine = StandIn::serve(&[(
        "/containers/shoal-seed-r1/stats?stream=false&one-shot=true",
        200,
        step,
    )]);
    let engine = engine.engine().await;
    let read = tree_usage(&engine, "shoal-seed-r1").await.unwrap().unwrap();
    assert_eq!((read.memory, read.resident), (350, 250), "{read:?}");
}
