use super::*;
use shoal_daemon_base::containers::{JobRuntime, RuntimeMode};
use shoal_protocol::containers::ContainerRuntime;

fn image() -> SeedImage {
    SeedImage {
        runtime: JobRuntime {
            runtime: ContainerRuntime::Docker,
            docker_host: "unix:///run/user/1000/docker.sock".into(),
            mode: RuntimeMode::Rootless,
        },
        name: "rust:1.85".into(),
        id: "sha256:abc".into(),
    }
}

fn texts(argv: Vec<OsString>) -> Vec<String> {
    (argv.into_iter())
        .map(|arg| arg.into_string().unwrap())
        .collect()
}

#[test]
fn a_step_runs_in_the_image_by_its_id_with_its_directories_at_their_host_paths() {
    let mounts = [
        Mount::writable("/seed/worktree".into()),
        Mount::writable("/repo/.git".into()),
        Mount {
            path: "/seed/container.gitconfig".into(),
            read_only: true,
        },
    ];
    let names = ["CARGO_HOME", shoal_core::env::PATH_PREFIX, "RUSTFLAGS"];
    let argv = run_argv(
        &image(),
        "shoal-seed-r1",
        (&mounts, Path::new("/seed/worktree")),
        names.into_iter(),
        &["cargo".into(), "build".into()],
    )
    .unwrap();
    assert_eq!(
        texts(argv),
        [
            "docker",
            "--host",
            "unix:///run/user/1000/docker.sock",
            "run",
            "--pull=never",
            "--entrypoint=",
            "--name",
            "shoal-seed-r1",
            "--volume",
            "/seed/worktree:/seed/worktree",
            "--volume",
            "/repo/.git:/repo/.git",
            "--volume",
            "/seed/container.gitconfig:/seed/container.gitconfig:ro",
            "--workdir",
            "/seed/worktree",
            "--env",
            "CARGO_HOME",
            "--env",
            "RUSTFLAGS",
            "sha256:abc",
            "cargo",
            "build",
        ]
    );
}

#[test]
fn a_steps_git_reads_the_denying_system_config_whatever_the_environment_sets() {
    let (image, seeds, alerts) = (image(), Seeds::default(), Alerts::default());
    let container = StepContainer {
        image: &image,
        name: "shoal-seed-r1".into(),
        mounts: Vec::new(),
        containers: &crate::stand_in::containers::NoRuntime,
        marker: "/seed/container".into(),
        repository: RepositoryId::from("r1".to_owned()),
        seeds: &seeds,
        alerts: &alerts,
        git_system: "/seed/container.gitconfig".into(),
    };
    let environment = BTreeMap::from([
        ("GIT_CONFIG_NOSYSTEM".to_owned(), OsString::from("1")),
        ("GIT_CONFIG_SYSTEM".to_owned(), OsString::from("/etc/other")),
        ("RUSTFLAGS".to_owned(), OsString::from("-Dwarnings")),
    ]);
    let argv = texts(
        container
            .argv(&[], Path::new("/seed"), &environment)
            .unwrap(),
    );
    let passed: Vec<&str> = (argv.windows(2))
        .filter(|pair| pair[0] == "--env")
        .map(|pair| pair[1].as_str())
        .collect();
    assert_eq!(
        passed,
        ["RUSTFLAGS", "GIT_CONFIG_SYSTEM", "GIT_CONFIG_NOSYSTEM"],
        "{argv:?}"
    );
    let mut command = tokio::process::Command::new("docker");
    command.env("GIT_CONFIG_NOSYSTEM", "1");
    container.deny_pushes(&mut command);
    let set: BTreeMap<_, _> = (command.as_std().get_envs())
        .map(|(name, value)| (name.to_owned(), value.map(ToOwned::to_owned)))
        .collect();
    assert_eq!(
        set.get(std::ffi::OsStr::new("GIT_CONFIG_SYSTEM")),
        Some(&Some("/seed/container.gitconfig".into()))
    );
    assert_eq!(
        set.get(std::ffi::OsStr::new("GIT_CONFIG_NOSYSTEM")),
        Some(&Some("0".into()))
    );
}

#[test]
fn a_directory_whose_path_holds_a_colon_is_refused() {
    let mounts = [Mount::writable("/seed:worktree".into())];
    let refused = run_argv(
        &image(),
        "shoal-seed-r1",
        (&mounts, Path::new("/seed:worktree")),
        std::iter::empty(),
        &[],
    )
    .unwrap_err();
    assert!(format!("{refused:#}").contains("colon"), "{refused:#}");
}

/// A runtime whose removals fail until `failures` of them have.
struct Refusing {
    failures: std::sync::Mutex<u32>,
    attempts: std::sync::Mutex<u32>,
}

impl Containers for Refusing {
    fn job_runtime(
        &self,
    ) -> futures_util::future::BoxFuture<'_, shoal_daemon_base::containers::RuntimeAnswer> {
        let runtime = image().runtime;
        Box::pin(async move { shoal_daemon_base::containers::RuntimeAnswer::Serves(runtime) })
    }

    fn image_id<'a>(
        &'a self,
        _: &'a JobRuntime,
        _: &'a str,
    ) -> futures_util::future::BoxFuture<'a, Result<Option<String>>> {
        unreachable!("a removal reads no image")
    }

    fn pull_image<'a>(
        &'a self,
        _: &'a JobRuntime,
        _: &'a str,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        unreachable!("a removal pulls no image")
    }

    fn container_usage<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> futures_util::future::BoxFuture<'a, Result<Option<TreeUsage>>> {
        unreachable!("a removal reads no usage")
    }

    fn container_oom_killed<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> futures_util::future::BoxFuture<'a, Result<bool>> {
        unreachable!("a removal reads no state")
    }

    fn remove_container<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        *self.attempts.lock().unwrap() += 1;
        let mut failures = self.failures.lock().unwrap();
        let removed = match *failures {
            0 => Ok(()),
            _ => {
                *failures -= 1;
                Err(anyhow::anyhow!("the container is in use"))
            }
        };
        Box::pin(async move { removed })
    }
}

/// The messages of the removals that kept failing.
#[derive(Default)]
struct Alerts(std::sync::Mutex<Vec<String>>);

impl RemovalAlerts for Alerts {
    fn removal_fails(&self, message: String) -> BoxFuture<'_, ()> {
        self.0.lock().unwrap().push(message);
        Box::pin(async {})
    }
}

/// A seed directory of the repository `r1` in a temporary directory.
fn seed_layout(root: &Path) -> Layout {
    let layout = Layout::new(root, &"r1".into());
    layout.claim().unwrap();
    layout
}

#[tokio::test(start_paused = true)]
async fn a_recorded_container_is_removed_again_until_its_api_confirms_it_gone() {
    let root = tempfile::tempdir().unwrap();
    let layout = seed_layout(root.path());
    // An earlier daemon recorded the launch, and its API refuses at first,
    // as a runtime's service that has not come back yet does.
    fs::write(layout.container_marker(), "unix:///run/podman.sock").unwrap();
    let runtime = Refusing {
        failures: std::sync::Mutex::new(3),
        attempts: std::sync::Mutex::new(0),
    };
    let (seeds, repository) = (Seeds::default(), RepositoryId::from("r1".to_owned()));
    let alerts = Alerts::default();
    let removal = remove_leftover((&runtime, &seeds, &alerts), (&repository, &layout));
    tokio::pin!(removal);
    tokio::select! {
        () = &mut removal => panic!("the API refuses the first removals"),
        () = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
    }
    // The container may still run, so the work's memory counts as unread.
    assert_eq!(seeds.container_memory(std::time::Instant::now()), None);
    removal.await;
    assert_eq!(*runtime.attempts.lock().unwrap(), 4);
    assert!(!layout.container_marker().exists());
    assert_eq!(seeds.container_memory(std::time::Instant::now()), Some(0));
    // Too few failures to tell the user.
    assert!(alerts.0.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_removal_that_keeps_failing_tells_the_user_and_ends_once_its_record_is_deleted() {
    let root = tempfile::tempdir().unwrap();
    let layout = seed_layout(root.path());
    fs::write(layout.container_marker(), "unix:///run/podman.sock").unwrap();
    let runtime = Refusing {
        failures: std::sync::Mutex::new(u32::MAX),
        attempts: std::sync::Mutex::new(0),
    };
    let (seeds, alerts) = (Seeds::default(), Alerts::default());
    let repository = RepositoryId::from("r1".to_owned());
    let removal = remove_leftover((&runtime, &seeds, &alerts), (&repository, &layout));
    tokio::pin!(removal);
    tokio::select! {
        () = &mut removal => panic!("the API refuses every removal"),
        () = tokio::time::sleep(std::time::Duration::from_secs(600)) => {}
    }
    let told = alerts.0.lock().unwrap().clone();
    assert_eq!(told.len(), 1, "{told:?}");
    let marker = layout.container_marker().display().to_string();
    assert!(told[0].contains(&marker), "{}", told[0]);
    fs::remove_file(layout.container_marker()).unwrap();
    removal.await;
    assert_eq!(seeds.container_memory(std::time::Instant::now()), Some(0));
}

#[tokio::test]
async fn without_a_recorded_launch_no_container_is_left_to_remove() {
    let root = tempfile::tempdir().unwrap();
    let layout = seed_layout(root.path());
    let runtime = Refusing {
        failures: std::sync::Mutex::new(0),
        attempts: std::sync::Mutex::new(0),
    };
    let (seeds, alerts) = (Seeds::default(), Alerts::default());
    remove_leftover((&runtime, &seeds, &alerts), (&"r1".into(), &layout)).await;
    assert_eq!(*runtime.attempts.lock().unwrap(), 0);
}
