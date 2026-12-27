use std::path::Path;

use serde_json::json;

use super::*;
use crate::ci::runner::JobMount;
use crate::ci::runs::JobShapes;
use shoal_forge_types::{numbers::PullNumber, raw::HttpMethod};

fn repo() -> ForgeRepo {
    ForgeRepo::parse("https://forge.example/team/repo").unwrap()
}

fn run(event: &str, payload: Value) -> Value {
    json!({
        "id": 24857,
        "index_in_repo": 15252,
        "event": event,
        "commit_sha": "abc123",
        "workflow_id": "ci.yml",
        "event_payload": payload.to_string(),
    })
}

#[test]
fn the_job_search_lists_waiting_jobs_and_skips_others() {
    assert_eq!(
        waiting_jobs_path(&["shoal", "linux", "linux-x86_64"].map(str::to_owned)),
        "actions/runners/jobs?labels=shoal%2Clinux%2Clinux-x86_64"
    );
    let waiting = json!({
        "handle": "h1", "id": 7, "run_id": 3, "name": "rust",
        "runs_on": ["shoal"], "status": "waiting",
    });
    assert_eq!(waiting_job(&waiting).unwrap(), Some(job()));
    let running =
        json!({"handle": "h2", "id": 8, "run_id": 3, "name": "rust", "status": "running"});
    assert_eq!(waiting_job(&running).unwrap(), None);
    assert!(waiting_job(&json!({"id": 9, "run_id": 3, "name": "rust"})).is_err());
}

fn job() -> WaitingJob {
    WaitingJob {
        handle: "h1".into(),
        id: JobId::new(7),
        run: RunId::new(3),
        name: "rust".into(),
        labels: vec!["shoal".into()].into(),
    }
}

#[test]
fn a_run_names_the_pr_or_branch_whose_ref_serves_its_commit() {
    // A force push can leave commit_sha on the PR's earlier head.
    let pull = run(
        "pull_request",
        json!({"number": 12, "pull_request": {"number": 12, "head": {"sha": "def456"}}}),
    );
    let read = job_run(&repo(), &pull).unwrap();
    assert_eq!(
        read.url.url(),
        "https://forge.example/team/repo/actions/runs/15252"
    );
    assert_eq!(read.workflow.as_deref(), Some("ci.yml"));
    assert_eq!(read.commit, "def456");
    assert_eq!(
        read.trigger,
        Trigger::Pull {
            number: PullNumber::new(12)
        }
    );
    assert_eq!(read.reference.as_deref(), Some("refs/pull/12/head"));
    assert!(!read.fork);
    let fork = run(
        "pull_request",
        json!({"number": 12, "pull_request": {"number": 12, "head": {"sha": "def456",
            "repo": {"full_name": "someone/repo"}}, "base": {"repo": {"full_name": "team/repo"}}}}),
    );
    assert!(job_run(&repo(), &fork).unwrap().fork);

    let mut target = run(
        "pull_request",
        json!({"number": 12, "pull_request": {"number": 12, "head": {"sha": "def456"}}}),
    );
    target["trigger_event"] = json!("pull_request_target");
    let target = job_run(&repo(), &target).unwrap();
    assert_eq!(
        (target.commit.as_str(), target.trigger, target.reference),
        ("abc123", Trigger::Other, None),
        "a run on the base branch's commit is no run of the PR's head"
    );
    let mut comment = run(
        "pull_request_comment",
        json!({"pull_request": {"number": 12, "head": {"sha": "def456"}}}),
    );
    comment["trigger_event"] = json!("issue_comment");
    let comment = job_run(&repo(), &comment).unwrap();
    assert_eq!(
        (comment.commit.as_str(), comment.trigger),
        ("abc123", Trigger::Other)
    );

    let push = job_run(&repo(), &run("push", json!({"ref": "refs/heads/main"}))).unwrap();
    assert_eq!(push.trigger, Trigger::Branch("main".into()));
    assert_eq!(push.reference.as_deref(), Some("refs/heads/main"));
    assert_eq!(push.commit, "abc123");
    let dispatch = run("workflow_dispatch", json!({"ref": "refs/heads/topic"}));
    let dispatch = job_run(&repo(), &dispatch).unwrap();
    assert_eq!(dispatch.trigger, Trigger::Branch("topic".into()));
    let tag = job_run(&repo(), &run("push", json!({"ref": "refs/tags/v1"}))).unwrap();
    assert_eq!(tag.trigger, Trigger::Other);
    assert_eq!(tag.reference.as_deref(), Some("refs/tags/v1"));
    let schedule = job_run(&repo(), &run("schedule", json!({}))).unwrap();
    assert_eq!(
        (schedule.trigger, schedule.reference),
        (Trigger::Other, None)
    );
}

#[test]
fn registration_and_deletion_act_on_the_repository_runner() {
    let request = register(&repo(), "shoal-host");
    assert_eq!(request.method, HttpMethod::Post);
    assert_eq!(request.endpoint, "repos/team/repo/actions/runners");
    assert_eq!(request.body.as_ref().unwrap()["name"], "shoal-host");
    let runner = registered(&json!({"id": 4, "uuid": "u", "token": "t"})).unwrap();
    assert_eq!(
        runner,
        RegisteredRunner {
            id: RunnerId::new(4),
            uuid: "u".into(),
            token: "t".into(),
        }
    );
    let request = Forgejo.delete_runner(&repo(), RunnerId::new(4)).unwrap();
    assert_eq!(request.method, HttpMethod::Delete);
    assert_eq!(request.endpoint, "repos/team/repo/actions/runners/4");
}

#[test]
fn one_job_claims_the_handle_on_the_host_backend_with_its_files_in_the_work_directory() {
    let runner = RegisteredRunner {
        id: RunnerId::new(4),
        uuid: "u".into(),
        token: "t".into(),
    };
    let labels = ["shoal", "macos", "macos-arm64"].map(str::to_owned);
    let job = job();
    let launch = JobLaunch {
        runner: Some(&runner),
        program: Path::new("/bin/forgejo-runner"),
        name: "shoal-host-1",
        work_dir: Path::new("/work dir"),
        labels: &labels,
        job: &job,
        backend: JobBackend::Host {
            env: &[("SHOAL_WORKSPACE_PATH".into(), "/work/ci rust".into())],
        },
        cache: None,
    };
    let command = job_command(&repo(), &launch).unwrap();
    let argv: Vec<_> = command
        .argv
        .iter()
        .map(|arg| arg.to_str().unwrap())
        .collect();
    assert_eq!(
        argv,
        [
            "/bin/forgejo-runner",
            "--config",
            "/work dir/config.yaml",
            "one-job",
            "--url",
            "https://forge.example",
            "--uuid",
            "u",
            "--token-url",
            "file:/work dir/token",
            "--handle",
            "h1",
            "--label",
            "shoal:host",
            "--label",
            "macos:host",
            "--label",
            "macos-arm64:host",
        ]
    );
    let [(token_file, token), (config_file, config)] = &command.files[..] else {
        panic!("{:?}", command.files);
    };
    assert_eq!(
        (token_file.as_path(), token.as_str()),
        (Path::new("/work dir/token"), "t")
    );
    assert_eq!(config_file, Path::new("/work dir/config.yaml"));
    assert!(
        config.contains("workdir_parent: \"/work dir/host\""),
        "{config}"
    );
    assert!(config.contains("file: \"/work dir/.runner\""), "{config}");
    assert!(
        config.contains("  envs:\n    \"SHOAL_WORKSPACE_PATH\": \"/work/ci rust\"\nhost:"),
        "{config}"
    );
    assert_eq!(
        (command.installation, command.runner),
        (None, None),
        "Forgejo's runner runs from where it is installed, as the repository's"
    );
}

#[test]
fn a_container_job_runs_every_label_in_the_image_without_shoal_s_variables_or_the_socket() {
    let runner = RegisteredRunner {
        id: RunnerId::new(4),
        uuid: "u".into(),
        token: "t".into(),
    };
    let labels = ["docker", "linux"].map(str::to_owned);
    let job = job();
    let containers = JobContainers {
        image: "node:lts".into(),
        docker_host: "unix:///run/docker.sock".into(),
        labels: vec![
            ("shoal.space".into(), "s1".into()),
            ("shoal.daemon".into(), "/state dir".into()),
        ],
        mounts: Vec::new(),
        env: Vec::new(),
    };
    let launch = JobLaunch {
        runner: Some(&runner),
        program: Path::new("/bin/forgejo-runner"),
        name: "shoal-host-1",
        work_dir: Path::new("/work"),
        labels: &labels,
        job: &job,
        backend: JobBackend::Container(&containers),
        cache: None,
    };
    let command = job_command(&repo(), &launch).unwrap();
    let labels: Vec<_> = (command.argv.iter())
        .skip_while(|arg| *arg != "--label")
        .map(|arg| arg.to_str().unwrap())
        .collect();
    assert_eq!(
        labels,
        [
            "--label",
            "docker:docker://node:lts",
            "--label",
            "linux:docker://node:lts"
        ]
    );
    // `env` sets the recorded API last, over what the worker configures.
    let start: Vec<_> = (command.argv.iter().take(3))
        .map(|arg| arg.to_str().unwrap())
        .collect();
    assert_eq!(
        start,
        [
            "/usr/bin/env",
            "DOCKER_HOST=unix:///run/docker.sock",
            "/bin/forgejo-runner"
        ]
    );
    assert!(command.env.is_empty(), "{:?}", command.env);
    let config = &command.files[1].1;
    assert!(config.contains("  envs:\nhost:"), "{config}");
    assert!(
        config.contains(
            "  options: \"--label 'shoal.space=s1' --label 'shoal.daemon=/state dir'\"\n"
        ),
        "{config}"
    );
    assert!(config.contains("  valid_volumes: []\n"), "{config}");
    assert!(config.contains("  docker_host: \"-\"\n"), "{config}");
}

#[test]
fn a_workspace_s_container_job_mounts_its_directories_and_gets_its_variables() {
    let runner = RegisteredRunner {
        id: RunnerId::new(4),
        uuid: "u".into(),
        token: "t".into(),
    };
    let labels = ["shoal", "docker"].map(str::to_owned);
    let job = job();
    let containers = JobContainers {
        image: "rust:1".into(),
        docker_host: "unix:///run/user/1000/docker.sock".into(),
        labels: vec![("shoal.space".into(), "s1".into())],
        mounts: vec![
            JobMount::at_host_path("/work/ci rust".into()),
            JobMount::at_host_path("/caches/[cargo]".into()),
            JobMount {
                source: "/work/jobs/1/cargo-home".into(),
                target: "/caches/cargo-home".into(),
            },
        ],
        env: vec![("SHOAL_WORKSPACE_PATH".into(), "/work/ci rust".into())],
    };
    let launch = JobLaunch {
        runner: Some(&runner),
        program: Path::new("/bin/forgejo-runner"),
        name: "shoal-host-1",
        work_dir: Path::new("/work"),
        labels: &labels,
        job: &job,
        backend: JobBackend::Container(&containers),
        cache: None,
    };
    let command = job_command(&repo(), &launch).unwrap();
    let config = &command.files[1].1;
    assert!(
        config.contains("  envs:\n    \"SHOAL_WORKSPACE_PATH\": \"/work/ci rust\"\nhost:"),
        "{config}"
    );
    assert!(
        config.contains(
            "  options: \"--label 'shoal.space=s1' --volume '/work/ci rust:/work/ci rust' \
             --volume '/caches/[cargo]:/caches/[cargo]' \
             --volume /work/jobs/1/cargo-home:/caches/cargo-home\"\n"
        ),
        "{config}"
    );
    assert!(
        config.contains(
            "  valid_volumes:\n    - \"/work/ci rust\"\n    - \"/caches/\\\\[cargo\\\\]\"\n    \
             - \"/work/jobs/1/cargo-home\"\n"
        ),
        "{config}"
    );
    assert!(config.contains("  docker_host: \"-\"\n"), "{config}");
}

#[test]
fn a_container_mounts_no_path_with_a_colon() {
    let refused = mount_path(Path::new("/work/a:b")).unwrap_err();
    assert!(format!("{refused:#}").contains("colon"), "{refused:#}");
}

fn cache() -> JobCache {
    JobCache {
        server: "http://127.0.0.1:4100/".into(),
        secret: "s3cret".into(),
    }
}

fn containers() -> JobContainers {
    JobContainers {
        image: "node:lts".into(),
        docker_host: "unix:///run/docker.sock".into(),
        labels: vec![("shoal.space".into(), "s1".into())],
        mounts: Vec::new(),
        env: Vec::new(),
    }
}

#[test]
fn a_host_job_s_runner_reaches_its_proxy_on_the_loopback_interface() {
    let config = runner_config(
        Path::new("/work"),
        &JobBackend::Host { env: &[] },
        Some(&cache()),
    )
    .unwrap();
    assert!(
        config.contains(
            "cache:\n  enabled: true\n  external_server: \"http://127.0.0.1:4100/\"\n  \
             secret: \"s3cret\"\n  host: \"127.0.0.1\"\n"
        ),
        "{config}"
    );
}

#[test]
fn a_container_job_reaches_its_proxy_at_the_host_s_address_on_its_network() {
    let containers = containers();
    let backend = JobBackend::Container(&containers);
    let config = runner_config(Path::new("/work"), &backend, Some(&cache())).unwrap();
    assert!(
        config.contains("  host: \"host.docker.internal\"\n"),
        "{config}"
    );
    assert!(
        config.contains(
            "  options: \"--add-host=host.docker.internal:host-gateway --label 'shoal.space=s1'\"\n"
        ),
        "{config}"
    );
}

#[test]
fn a_job_without_the_machine_s_server_has_no_cache() {
    let containers = containers();
    let backend = JobBackend::Container(&containers);
    let config = runner_config(Path::new("/work"), &backend, None).unwrap();
    assert!(config.contains("cache:\n  enabled: false\n"), "{config}");
    assert!(
        config.contains("  options: \"--label 'shoal.space=s1'\"\n"),
        "{config}"
    );
}
