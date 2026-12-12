use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use super::*;

#[test]
fn a_grant_puts_in_what_circulation_lacks() {
    let tokens = Tokens {
        circulating: 2,
        idle: 0,
    };
    assert_eq!(adjust(5, tokens), Adjust::Put(3));
}

#[test]
fn a_smaller_grant_takes_back_only_what_reached_the_fifo() {
    let tokens = Tokens {
        circulating: 6,
        idle: 1,
    };
    assert_eq!(adjust(2, tokens), Adjust::TakeIdle(1));
}

#[test]
fn a_smaller_grant_with_every_token_held_waits_for_them() {
    let tokens = Tokens {
        circulating: 6,
        idle: 0,
    };
    assert_eq!(adjust(2, tokens), Adjust::Keep);
}

#[test]
fn a_fifo_counts_the_tokens_put_in_and_gives_back_what_it_holds() {
    let parent = tempfile::tempdir().unwrap();
    let fifo = Fifo::create_in(parent.path()).unwrap();
    fifo.put(3).unwrap();
    assert_eq!(fifo.idle().unwrap(), 3);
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
            circulating: 2,
            idle: 0
        }
    );
}

#[test]
fn a_fifo_path_with_whitespace_is_refused() {
    let parent = tempfile::tempdir().unwrap();
    let spaced = parent.path().join("shoal state");
    let refused = Fifo::create_in(&spaced).unwrap_err().to_string();
    assert!(refused.contains("whitespace"), "{refused}");
}

#[test]
fn the_fifo_goes_with_its_jobserver() {
    let parent = tempfile::tempdir().unwrap();
    drop(Jobserver::create_in(parent.path()).unwrap());
    assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 0);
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

/// Write a cargo workspace of [`PACKAGES`] under `root`.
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

/// Start `cargo build` of the workspace at `root` under `jobserver`, asked
/// for more jobs than it may run, with its build scripts marking `marks`.
fn cargo_build(root: &Path, marks: &Path, jobserver: &Jobserver) -> Child {
    let mut command = Command::new("cargo");
    for variable in [
        "MFLAGS",
        "CARGO_TARGET_DIR",
        "CARGO_BUILD_JOBS",
        "RUSTC_WRAPPER",
    ] {
        command.env_remove(variable);
    }
    command
        .args(["build", "--offline", "--quiet", "--workspace", "-j", "8"])
        .current_dir(root)
        .envs(jobserver.environment())
        .env("CARGO_TARGET_DIR", root.join("target"))
        .env("SHOAL_TEST_MARKS", marks)
        .stdin(Stdio::null())
        .spawn()
        .unwrap()
}

/// The build scripts marked running in `marks`.
fn running(marks: &Path) -> usize {
    (fs::read_dir(marks).unwrap())
        .filter(|entry| {
            let name = entry.as_ref().unwrap().file_name();
            name.to_string_lossy().starts_with("running-")
        })
        .count()
}

/// Wait until `count` build scripts run, failing should cargo hang.
fn wait_for_running(marks: &Path, count: usize) {
    let hang_guard = Instant::now() + Duration::from_secs(600);
    while running(marks) < count {
        assert!(
            Instant::now() < hang_guard,
            "{count} build scripts never ran"
        );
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
            let (running, released) = text.split_once(' ').unwrap();
            (path, running.parse().unwrap(), released == "true")
        })
        .collect()
}

#[test]
fn cargo_runs_as_many_jobs_as_tokens_added_mid_run_allow() {
    let root = tempfile::tempdir().unwrap();
    let marks = root.path().join("marks");
    fs::create_dir(&marks).unwrap();
    cargo_workspace(root.path());
    let jobserver = Jobserver::create_in(&root.path().join("jobservers")).unwrap();
    let mut cargo = cargo_build(root.path(), &marks, &jobserver);
    wait_for_running(&marks, 1);
    jobserver.grant(2).unwrap();
    wait_for_running(&marks, 3);
    fs::write(marks.join("released"), "").unwrap();
    assert!(cargo.wait().unwrap().success(), "cargo failed");
    let before_release: Vec<_> = (seen(&marks).into_iter())
        .filter(|(_, _, released)| !released)
        .collect();
    let most = before_release.iter().map(|(_, running, _)| *running).max();
    assert_eq!(most, Some(3), "build scripts saw {before_release:?}");
}
