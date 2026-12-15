use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use std::os::unix::fs::FileTypeExt;

use super::*;

#[test]
fn a_grant_puts_in_what_circulation_lacks() {
    let tokens = Tokens {
        granted: 0,
        circulating: 2,
        idle: 0,
    };
    assert_eq!(adjust(5, tokens), Adjust::Put(3));
}

#[test]
fn a_smaller_grant_takes_back_only_what_reached_the_fifo() {
    let tokens = Tokens {
        granted: 0,
        circulating: 6,
        idle: 1,
    };
    assert_eq!(adjust(2, tokens), Adjust::TakeIdle(1));
}

#[test]
fn a_smaller_grant_with_every_token_held_waits_for_them() {
    let tokens = Tokens {
        granted: 0,
        circulating: 6,
        idle: 0,
    };
    assert_eq!(adjust(2, tokens), Adjust::Keep);
}

#[test]
fn a_fifo_gives_back_at_most_the_tokens_put_in() {
    let parent = tempfile::tempdir().unwrap();
    let fifo = Fifo::create_in(parent.path()).unwrap();
    fifo.put(3).unwrap();
    assert_eq!(fifo.take_at_most(5).unwrap(), 3);
    assert_eq!(fifo.take_at_most(1).unwrap(), 0);
}

#[test]
fn a_jobserver_takes_back_tokens_beyond_a_smaller_grant_as_they_return() {
    let parent = tempfile::tempdir().unwrap();
    let jobserver = Jobserver::create_in(parent.path()).unwrap();
    jobserver.grant(4).unwrap();
    assert_eq!(jobserver.fifo.take_at_most(4).unwrap(), 4);
    jobserver.grant(1).unwrap();
    // Two jobs end and give their tokens back.
    jobserver.fifo.put(2).unwrap();
    let tokens = jobserver.follow().unwrap();
    assert_eq!(
        tokens,
        Tokens {
            granted: 1,
            circulating: 2,
            idle: 0
        }
    );
}

#[test]
fn the_fifo_goes_with_its_jobserver() {
    let parent = tempfile::tempdir().unwrap();
    drop(Jobserver::create_in(parent.path()).unwrap());
    assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 0);
}

#[test]
fn a_fifo_at_a_path_replaces_what_is_there_and_goes_with_its_jobserver() {
    let parent = tempfile::tempdir().unwrap();
    let path = parent.path().join("job").join("jobserver");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "left by a wrapper that died").unwrap();
    let jobserver = Jobserver::at(&path).unwrap();
    assert!(fs::metadata(&path).unwrap().file_type().is_fifo());
    drop(jobserver);
    assert!(!path.exists());
}

/// The packages of the cargo workspace [`cargo_workspace`] writes, each a
/// build script that waits for the test.
const PACKAGES: [&str; 4] = ["first", "second", "third", "fourth"];

/// A build script that marks itself running in the directory
/// `SHOAL_TEST_MARKS` names, records how many ran then, and waits until the
/// test releases it.
const BUILD_SCRIPT: &str = r#"
use std::{fs, path::PathBuf, thread, time::Duration};

fn main() {
    let marks = PathBuf::from(std::env::var_os("SHOAL_TEST_MARKS").unwrap());
    let name = std::env::var("CARGO_PKG_NAME").unwrap();
    fs::write(marks.join(format!("running-{name}")), "").unwrap();
    let running = fs::read_dir(&marks)
        .unwrap()
        .filter(|entry| entry.as_ref().unwrap().file_name().to_string_lossy().starts_with("running-"))
        .count();
    let released = marks.join("released").exists();
    fs::write(marks.join(format!("seen-{name}")), format!("{running} {released}")).unwrap();
    while !marks.join("released").exists() {
        thread::sleep(Duration::from_millis(20));
    }
}
"#;

fn cargo_workspace(root: &Path) {
    let members = PACKAGES.map(|package| format!("\"{package}\"")).join(", ");
    let manifest = format!("[workspace]\nmembers = [{members}]\nresolver = \"2\"\n");
    fs::write(root.join("Cargo.toml"), manifest).unwrap();
    for package in PACKAGES {
        let dir = root.join(package);
        fs::create_dir_all(dir.join("src")).unwrap();
        let manifest = format!(
            "[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2021\"\nbuild = \"build.rs\"\n"
        );
        fs::write(dir.join("Cargo.toml"), manifest).unwrap();
        fs::write(dir.join("build.rs"), BUILD_SCRIPT).unwrap();
        fs::write(dir.join("src/lib.rs"), "").unwrap();
    }
}

fn cargo_through_python(root: &Path, marks: &Path, jobserver: &Jobserver) -> Child {
    let mut command = Command::new("python3");
    command.args([
        "-c",
        "import subprocess, sys; subprocess.run(sys.argv[1:], check=True)",
        "cargo",
    ]);
    configure_build(&mut command, root, marks);
    command.envs(jobserver.environment(&command, |_| None));
    jobserver.pass_to(&mut command);
    command.spawn().unwrap()
}

fn cargo_command(root: &Path, marks: &Path) -> Command {
    let mut command = Command::new("cargo");
    configure_build(&mut command, root, marks);
    command
}

fn configure_build(command: &mut Command, root: &Path, marks: &Path) {
    for variable in [
        "MFLAGS",
        "CARGO_TARGET_DIR",
        "CARGO_BUILD_JOBS",
        "RUSTC_WRAPPER",
    ] {
        command.env_remove(variable);
    }
    for variable in ["MAKEFLAGS", "CARGO_MAKEFLAGS", "GNUMAKEFLAGS"] {
        command.env_remove(variable);
    }
    command
        .args(["build", "--offline", "--quiet", "--workspace", "-j", "8"])
        .current_dir(root)
        .env("CARGO_TARGET_DIR", root.join("target"))
        .env("SHOAL_TEST_MARKS", marks)
        .stdin(Stdio::null());
}

/// A job writes its observation after it reads whether it was released,
/// so a job counted here saw no release.
fn observed(marks: &Path) -> usize {
    (fs::read_dir(marks).unwrap())
        .filter(|entry| {
            let name = entry.as_ref().unwrap().file_name();
            name.to_string_lossy().starts_with("seen-")
        })
        .count()
}

fn wait_for_observations(marks: &Path, count: usize) {
    let hang_guard = Instant::now() + Duration::from_secs(600);
    while observed(marks) < count {
        assert!(Instant::now() < hang_guard, "{count} jobs never ran");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What each build script saw as it started: how many ran then, and
/// whether the test had released them.
fn seen(marks: &Path) -> Vec<(PathBuf, usize, bool)> {
    (fs::read_dir(marks).unwrap())
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("seen-")
        })
        .map(|path| {
            let text = fs::read_to_string(&path).unwrap();
            let (running, released) = text.trim().split_once(' ').unwrap();
            (path, running.parse().unwrap(), released == "true")
        })
        .collect()
}

/// Start `build` with one job, grant two tokens once it runs, and check
/// that it then ran three jobs at once and no more.
fn runs_as_many_jobs_as_tokens_allow(root: &Path, build: impl FnOnce(&Path, &Jobserver) -> Child) {
    let jobserver = Jobserver::create_in(&root.join("jobservers")).unwrap();
    runs_as_many_jobs_as_granted(root, jobserver, build);
}

fn runs_as_many_jobs_as_granted(
    root: &Path,
    jobserver: Jobserver,
    build: impl FnOnce(&Path, &Jobserver) -> Child,
) {
    let marks = root.join("marks");
    fs::create_dir(&marks).unwrap();
    let mut child = build(&marks, &jobserver);
    wait_for_observations(&marks, 1);
    jobserver.grant(2).unwrap();
    wait_for_observations(&marks, 3);
    let tokens = jobserver.follow().unwrap();
    fs::write(marks.join("released"), "").unwrap();
    assert!(child.wait().unwrap().success(), "the build failed");
    assert_eq!(tokens.idle, 0, "{tokens:?}");
    let before_release: Vec<_> = (seen(&marks).into_iter())
        .filter(|(_, _, released)| !released)
        .collect();
    let most = before_release.iter().map(|(_, running, _)| *running).max();
    assert_eq!(most, Some(3), "jobs saw {before_release:?}");
}

#[test]
fn cargo_follows_token_grants_without_inheriting_descriptors() {
    let root = tempfile::tempdir().unwrap();
    cargo_workspace(root.path());
    runs_as_many_jobs_as_tokens_allow(root.path(), |marks, jobserver| {
        cargo_through_python(root.path(), marks, jobserver)
    });
}

#[test]
fn cargo_follows_a_fifo_that_cargo_makeflags_alone_names() {
    let root = tempfile::tempdir().unwrap();
    cargo_workspace(root.path());
    let fifo = root.path().join("tmp").join("jobserver");
    let jobserver = Jobserver::at(&fifo).unwrap();
    runs_as_many_jobs_as_granted(root.path(), jobserver, |marks, _| {
        let mut command = cargo_command(root.path(), marks);
        command.env("CARGO_MAKEFLAGS", fifo_flags(&fifo).unwrap());
        command.spawn().unwrap()
    });
}

/// The same marks as [`BUILD_SCRIPT`]'s, from a make recipe.
const MAKE_JOB: &str = r#"marks="$1"; name="$2"
: > "$marks/running-$name"
running=$(ls "$marks" | grep -c '^running-')
released=false; [ -e "$marks/released" ] && released=true
echo "$running $released" > "$marks/seen-$name"
while [ ! -e "$marks/released" ]; do sleep 0.02; done
"#;

#[test]
fn make_runs_as_many_jobs_as_tokens_added_mid_run_allow() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("job.sh"), MAKE_JOB).unwrap();
    let recipes = "all: a b c d\na b c d:\n\t@sh job.sh $(MARKS) $@\n";
    fs::write(root.path().join("Makefile"), recipes).unwrap();
    runs_as_many_jobs_as_tokens_allow(root.path(), |marks, jobserver| {
        let mut command = Command::new("make");
        command
            .args(["--no-print-directory", "all"])
            .arg(format!("MARKS={}", marks.display()))
            .current_dir(root.path())
            .env_remove("MFLAGS")
            .stdin(Stdio::null());
        command.envs(jobserver.environment(&command, |_| None));
        jobserver.pass_to(&mut command);
        command.spawn().unwrap()
    });
}

#[test]
fn make_accepts_the_jobserver_that_cargo_build_scripts_forward() {
    check_forwarding(|dir| cargo_command(dir, dir));
}

#[test]
fn make_accepts_the_jobserver_forwarded_through_shell_and_cargo() {
    check_wrapped_cargo("sh", &["-c", "cargo build --offline --quiet"]);
}

#[test]
fn shell_options_before_c_preserve_cargo_descriptors() {
    check_wrapped_cargo("bash", &["-e", "-c", "cargo build --offline --quiet"]);
}

#[test]
fn env_unset_preserves_cargo_descriptors() {
    check_wrapped_cargo(
        "env",
        &[
            "-u",
            "RUSTC_WRAPPER",
            "cargo",
            "build",
            "--offline",
            "--quiet",
        ],
    );
}

fn check_wrapped_cargo(program: &str, args: &[&str]) {
    check_forwarding(|dir| {
        let mut command = Command::new(program);
        command.args(args).current_dir(dir);
        command
    });
}

#[test]
fn recursive_make_accepts_the_jobserver_that_cargo_build_scripts_forward() {
    check_forwarding(|dir| {
        let mut command = Command::new("make");
        command.arg("build").current_dir(dir);
        command
    });
}

fn check_forwarding(build: impl FnOnce(&Path) -> Command) {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    fs::create_dir(dir.join("src")).unwrap();
    fs::write(dir.join("src/lib.rs"), "").unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"forward\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("build.rs"),
        r#"fn main() {
    let flags = std::env::var_os("CARGO_MAKEFLAGS").unwrap();
    let status = std::process::Command::new("make")
        .env("MAKEFLAGS", flags)
        .status().unwrap();
    assert!(status.success());
}"#,
    )
    .unwrap();
    fs::write(
        dir.join("Makefile"),
        "all:\n\t@echo '$(MAKEFLAGS)' > flags\nbuild:\n\t+cargo build --offline --quiet\n",
    )
    .unwrap();
    let jobserver = Jobserver::create().unwrap();
    let mut command = build(dir);
    command
        .env_remove("MFLAGS")
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .env_remove("RUSTC_WRAPPER");
    command.envs(jobserver.environment(&command, |_| None));
    jobserver.pass_to(&mut command);
    assert!(command.status().unwrap().success());
    let flags = fs::read_to_string(dir.join("flags")).unwrap();
    let fd = jobserver.fifo.for_clients.as_raw_fd();
    let fifo = jobserver.fifo.place.path();
    assert!(
        flags.contains(&format!("={fd},{fd}"))
            || flags.contains(&format!("fifo:{}", fifo.display())),
        "{flags}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn recursive_make_recipe_keeps_the_descriptors_gcc_12_reads() {
    let jobs = Jobserver::create().unwrap();
    let fd = jobs.fifo.for_clients.as_raw_fd();
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("Makefile"),
        format!("all:\n\t+@test -p /proc/self/fd/{fd} && echo \"$$MAKEFLAGS\" > flags\n"),
    )
    .unwrap();
    let mut command = Command::new("make");
    command.current_dir(root.path()).env_remove("MFLAGS");
    command.envs(jobs.environment(&command, |_| None));
    jobs.pass_to(&mut command);
    assert!(command.status().unwrap().success());
    let flags = fs::read_to_string(root.path().join("flags")).unwrap();
    let auth = flags
        .split_ascii_whitespace()
        .find_map(|word| word.strip_prefix("--jobserver-auth="));
    let expected = format!("{fd},{fd}");
    match auth {
        Some(value) => assert_eq!(value, expected, "{flags}"),
        None => assert!(
            flags.contains(&format!("--jobserver-fds={expected}")),
            "{flags}"
        ),
    }
}
