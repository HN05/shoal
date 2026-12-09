//! Fixture homes: temporary directories named for the test process that
//! made them, removed with what still runs in them when dropped, or once
//! that process is gone, as when a signal ends a test before any drop runs,
//! by the watcher it started or a later test.
use std::{
    fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Once,
    time::{Duration, Instant},
};

use rustix::{
    io::Errno,
    process::{Pid, Signal},
};
use tempfile::TempDir;

/// Where homes go, outside a runner's `TMPDIR`, which can make socket
/// paths in them too long.
const PARENT: &str = "/tmp";

/// A fixture home, `/tmp/.t<pid>.<random>` after the test process that
/// owns it: short, since socket paths in it are near their limit.
pub struct Home {
    dir: TempDir,
}

impl Home {
    /// A new home, after removing those whose test processes are gone, with
    /// this process's watcher started.
    pub fn new() -> Self {
        static SWEEP: Once = Once::new();
        SWEEP.call_once(|| {
            remove_abandoned();
            watch_this_process();
        });
        let dir = tempfile::Builder::new()
            .prefix(&format!(".t{}.", std::process::id()))
            .rand_bytes(4)
            .tempdir_in(PARENT)
            .unwrap();
        Self { dir }
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }
}

/// The processes a fixture's commands leave in its home, such as the agent
/// of a `shoal start` a test killed, place watchers, zmx workers and a
/// demo's server, many in sessions of their own whose parents exited, stop
/// before it goes: one still running would never end, and one writing into
/// it while it is removed would keep it.
impl Drop for Home {
    fn drop(&mut self) {
        stop_processes_in(&[self.path().to_owned()]);
        remove_home(self.path());
    }
}

/// The variable naming the test process whose homes [`sweep_after_exit`]
/// removes.
const WATCHED: &str = "SHOAL_TEST_HOMES_OF";

/// Start this test binary's [`sweep_after_exit`] as this process's watcher,
/// which holds the read end of a pipe whose write end this process keeps
/// until it exits, however it exits: a signal that ends the test before its
/// drops run then leaves nothing running in its homes, even when no later
/// test sweeps them. The watcher has a session of its own, which the
/// signals for the test's process group or terminal do not reach.
fn watch_this_process() {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            &super::test_name(module_path!(), "sweep_after_exit"),
            "--ignored",
        ])
        .env(WATCHED, std::process::id().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    in_own_session(&mut command);
    // The watcher, never waited for, outlives this process, and no other
    // child inherits the write end, which closes on exec.
    std::mem::forget(command.spawn().unwrap());
}

/// Start `command` in a session of its own.
fn in_own_session(command: &mut Command) {
    // SAFETY: setsid is async-signal-safe and allocates nothing.
    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()?;
            Ok(())
        });
    }
}

/// The watcher [`watch_this_process`] starts: once its input ends, as the
/// test process that keeps the other end exits, stop what runs in that
/// process's homes and remove them.
#[test]
#[ignore = "the watcher each test process starts for its homes"]
fn sweep_after_exit() {
    let Some(watched) = std::env::var(WATCHED)
        .ok()
        .and_then(|pid| pid.parse().ok())
        .and_then(Pid::from_raw)
    else {
        return;
    };
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
    remove_homes(|owner| owner == watched);
}

/// Stop the processes of the homes whose test processes are gone, and
/// remove the homes. Another test may sweep the same ones meanwhile.
pub fn remove_abandoned() {
    remove_homes(gone);
}

/// Stop the processes of the homes whose owners `owned` selects, and remove
/// the homes.
fn remove_homes(owned: impl Fn(Pid) -> bool) {
    let Ok(entries) = fs::read_dir(PARENT) else {
        return;
    };
    let homes: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| owner(&entry.file_name().to_string_lossy()).is_some_and(&owned))
        .map(|entry| entry.path())
        .collect();
    if homes.is_empty() {
        return;
    }
    stop_processes_in(&homes);
    for home in homes {
        remove_home(&home);
    }
}

/// Remove `home`, with the read-only directories in it, such as a review's
/// detached checkout, which a removal fails on until they are writable
/// again. A home that stayed would be swept again by every later test.
fn remove_home(home: &Path) {
    if fs::remove_dir_all(home).is_ok() || !home.exists() {
        return;
    }
    let _ = make_directories_writable(home);
    let _ = fs::remove_dir_all(home);
}

/// Give the owner write access to `path` and every directory below it,
/// following no symbolic link.
fn make_directories_writable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() {
        return Ok(());
    }
    let mode = metadata.permissions().mode();
    if mode & 0o700 != 0o700 {
        fs::set_permissions(path, fs::Permissions::from_mode(mode | 0o700))?;
    }
    for entry in fs::read_dir(path)? {
        let _ = make_directories_writable(&entry?.path());
    }
    Ok(())
}

fn owner(name: &str) -> Option<Pid> {
    let (pid, _) = name.strip_prefix(".t")?.split_once('.')?;
    Pid::from_raw(pid.parse().ok().filter(|pid| *pid > 0)?)
}

/// Whether process `pid` no longer exists. A process that took over its ID
/// keeps its home until it too is gone.
fn gone(pid: Pid) -> bool {
    rustix::process::test_kill_process(pid) == Err(Errno::SRCH)
}

/// Kill, with their groups, the processes that work in one of `homes` or
/// name one on their command line, until none is left or ten seconds pass.
fn stop_processes_in(homes: &[PathBuf]) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let found = processes_in(homes);
        if found.is_empty() || Instant::now() >= deadline {
            break;
        }
        for pid in &found {
            let _ = if rustix::process::getpgid(Some(*pid)) == Ok(*pid) {
                rustix::process::kill_process_group(*pid, Signal::KILL)
            } else {
                rustix::process::kill_process(*pid, Signal::KILL)
            };
        }
        wait_while_any_runs(&found);
    }
}

/// Wait a little while one of `pids` still runs, so the next scan finds
/// only what they left. A zombie runs until its parent reaps it, which the
/// scan leaves out, so the wait ends after a while whatever runs.
fn wait_while_any_runs(pids: &[Pid]) {
    let deadline = Instant::now() + Duration::from_millis(25);
    let runs = |pid: &Pid| rustix::process::test_kill_process(*pid).is_ok();
    while Instant::now() < deadline && pids.iter().any(runs) {
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The IDs of the processes, other than zombies and this one, that work in
/// one of `homes` or name a path in one on their command line.
fn processes_in(homes: &[PathBuf]) -> Vec<Pid> {
    let named: Vec<String> = (homes.iter())
        .map(|home| format!("{}/", home.display()))
        .collect();
    let mut found = processes_naming(&named);
    // The kernel reports working directories with symbolic links resolved.
    let homes: Vec<PathBuf> = (homes.iter())
        .filter_map(|home| fs::canonicalize(home).ok())
        .collect();
    // A scan that fails leaves its processes rather than panicking in a drop.
    let working = shoal_core::test_support::working_directories().unwrap_or_default();
    found.extend(
        (working.into_iter())
            .filter(|(_, directory)| homes.iter().any(|home| directory.starts_with(home)))
            .filter_map(|(pid, _)| Pid::from_raw(pid.try_into().ok()?)),
    );
    found
}

/// The IDs of the processes whose command line contains one of `texts`,
/// other than zombies.
fn processes_naming(texts: &[String]) -> Vec<Pid> {
    let Ok(output) = Command::new("ps")
        .args(["-ax", "-ww", "-o", "pid=,stat=,command="])
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| texts.iter().any(|text| line.contains(text.as_str())))
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = Pid::from_raw(fields.next()?.parse().ok()?)?;
            let stat = fields.next()?;
            (!stat.starts_with('Z')).then_some(pid)
        })
        .collect()
}
