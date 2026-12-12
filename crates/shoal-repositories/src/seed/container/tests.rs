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
    let mounts = [PathBuf::from("/seed/worktree"), PathBuf::from("/repo/.git")];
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
            "--rm",
            "--pull=never",
            "--entrypoint=",
            "--name",
            "shoal-seed-r1",
            "--volume",
            "/seed/worktree:/seed/worktree",
            "--volume",
            "/repo/.git:/repo/.git",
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
fn a_directory_whose_path_holds_a_colon_is_refused() {
    let mounts = [PathBuf::from("/seed:worktree")];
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
