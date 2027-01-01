use std::{
    ffi::{OsStr, OsString},
    fmt, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

pub use self::repositories::{
    commit, commit_as, git_with_identity, reftable_repository, repository, repository_with,
    set_config,
};
use crate::{
    paths::Paths,
    process::identity::{self, Identity},
};

pub mod ports;
pub mod properties;
pub mod replay;
mod repositories;
pub mod stalls;
pub mod steps;
pub mod subvolumes;
#[cfg(test)]
mod tests;

const RUNNER_PREFIXES: [&str; 12] = [
    "SHOAL_",
    "XDG_",
    "HAPPY_",
    "GIT_",
    "HERDR_",
    "ZMX_",
    "REX_",
    "TERM",
    "TMUX",
    "ZELLIJ",
    "CLAUDE",
    "ANTHROPIC_",
];

const RUNNER_VARIABLES: [&str; 5] = [
    "CODEX_HOME",
    "ENABLE_PROMPT_CACHING_1H",
    "FORCE_PROMPT_CACHING_5M",
    "BASH_ENV",
    "ENV",
];

/// Without stdin: a command that read an open pipe or socket to its end would
/// wait forever.
pub fn isolate<'a>(command: &'a mut Command, root: &Path) -> &'a mut Command {
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(|name| {
            RUNNER_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix))
                || RUNNER_VARIABLES.contains(&name)
        }) {
            command.env_remove(name);
        }
    }
    command
        .current_dir(root)
        .env("HOME", root)
        .env("ZDOTDIR", root)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(GIT_CEILING, git_ceilings())
        .env(shoal_protocol::env::TEST_FIXED_HOST, "1")
        .stdin(std::process::Stdio::null())
}

const GIT_CEILING: &str = "GIT_CEILING_DIRECTORIES";

/// A repository a stray command made above the temporary directories, such as
/// in the repository directory that holds a Shoal runner's `TMPDIR`, must never
/// take in a test's directory.
fn git_ceilings() -> OsString {
    let inherited = std::env::var_os(GIT_CEILING).unwrap_or_default();
    // An empty entry would stop Git resolving the symlinks of those after it.
    let mut ceilings: Vec<_> = std::env::split_paths(&inherited)
        .filter(|ceiling| !ceiling.as_os_str().is_empty())
        .collect();
    for temporary in [std::env::temp_dir(), PathBuf::from("/tmp")] {
        if !ceilings.contains(&temporary) {
            ceilings.push(temporary);
        }
    }
    std::env::join_paths(ceilings).unwrap()
}

/// # Safety
/// Call before any other thread exists.
pub unsafe fn stop_git_at_temporary_directories() {
    // SAFETY: the caller guarantees no other thread reads the environment.
    unsafe { std::env::set_var(GIT_CEILING, git_ceilings()) };
}

/// A macOS developer tool shim looks the developer directory up on every run,
/// which nearly doubles what a Git command costs, and tests run Git many times
/// each.
pub fn developer_tools() -> Option<&'static Path> {
    static TOOLS: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let find = || {
        let output = Command::new("xcode-select").arg("-p").output().ok()?;
        let developer = String::from_utf8(output.stdout).ok()?;
        let tools = Path::new(developer.trim()).join("usr/bin");
        tools.join("git").exists().then_some(tools)
    };
    let tools = TOOLS.get_or_init(|| cfg!(target_os = "macos").then(find).flatten());
    tools.as_deref()
}

pub fn with_developer_tools(path: &OsStr) -> OsString {
    let directories = std::env::split_paths(path).flat_map(|directory| {
        let tools = (directory == Path::new("/usr/bin")).then(developer_tools);
        tools
            .flatten()
            .map(Path::to_path_buf)
            .into_iter()
            .chain([directory])
    });
    std::env::join_paths(directories).unwrap()
}

/// # Safety
/// Call before any other thread exists.
pub unsafe fn run_developer_tools_directly() {
    if developer_tools().is_none() {
        return;
    }
    let path = with_developer_tools(&std::env::var_os("PATH").unwrap_or_default());
    // SAFETY: the caller guarantees no other thread reads the environment.
    unsafe { std::env::set_var("PATH", path) };
}

fn git_program() -> PathBuf {
    developer_tools().map_or_else(|| "git".into(), |tools| tools.join("git"))
}

pub fn git(repo: &Path, args: &[&str]) -> String {
    let output = isolate(&mut Command::new(git_program()), repo)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git in {} {args:?}: {}",
        repo.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// `Output`'s `Debug` lists bytes rather than text.
pub fn printed(output: &Output) -> Printed<'_> {
    Printed(output)
}

pub struct Printed<'a>(&'a Output);

impl fmt::Display for Printed<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Output {
            status,
            stdout,
            stderr,
        } = self.0;
        write!(
            formatter,
            "{status}\n--- stdout ---\n{}\n--- stderr ---\n{}",
            String::from_utf8_lossy(stdout),
            String::from_utf8_lossy(stderr),
        )
    }
}

pub fn global_config(text: &str) -> crate::config::Config {
    crate::config::Config::from_toml(&format!("{BASE_CONFIG}{text}")).unwrap()
}

/// Only the CLI runs the tracked setup `copy_ignored` needs. Messages settle at
/// once, so a test reads one without waiting for a run of them to settle.
const BASE_CONFIG: &str = "setup.copy_ignored = false\nalerts.settle_seconds = 0\n";

pub fn write_global_config(paths: &Paths, text: &str) {
    write_beside_global_config(paths, "config.toml", &format!("{BASE_CONFIG}{text}"));
}

pub fn write_beside_global_config(paths: &Paths, name: &str, text: &str) {
    let config = crate::config::Config::path(paths);
    let path = config.parent().unwrap().join(name);
    crate::config_file::refuse_user_config(&path).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
}

pub fn isolated_test(root: &Path, name: &str) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
    isolate(command.as_std_mut(), root);
    command
        .args(["--exact", name, "--ignored", "--nocapture"])
        .env("SHOAL_TEST_HELPER", "1")
        // The helper runs CLI handlers in-process; give its test thread the
        // stack the CLI's runtime threads get, which Linux debug builds need.
        .env("RUST_MIN_STACK", crate::WORKER_STACK.to_string())
        .kill_on_drop(true);
    command
}

pub async fn in_new_terminal(root: &Path, name: &str) -> std::process::Output {
    let Pty { master, slave, .. } = Pty::open();
    let mut helper = isolated_test(root, name);
    helper.stdin(slave);
    // SAFETY: the hook makes only direct system calls.
    unsafe {
        helper.pre_exec(control_terminal_on_stdin);
    }
    let output = stalls::guard_within(
        2 * stalls::HANG_LIMIT,
        "the test helper in a new terminal",
        helper.output(),
    )
    .await
    .unwrap();
    // The terminal stays until the helper is done with it.
    drop(master);
    output
}

pub struct Pty {
    pub master: fs::File,
    pub slave: fs::File,
    pub device: PathBuf,
}

impl Pty {
    pub fn open() -> Self {
        use rustix::{
            fs::{Mode, OFlags},
            pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
        };
        use std::os::unix::ffi::OsStringExt as _;

        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&master).unwrap();
        unlockpt(&master).unwrap();
        let device = ptsname(&master, Vec::new()).unwrap();
        let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
        let slave = rustix::fs::open(device.as_c_str(), flags, Mode::empty()).unwrap();
        Self {
            master: master.into(),
            slave: slave.into(),
            device: OsString::from_vec(device.into_bytes()).into(),
        }
    }
}

/// A `pre_exec` hook may call it: it makes only direct system calls.
pub fn control_terminal_on_stdin() -> std::io::Result<()> {
    rustix::process::setsid()?;
    rustix::process::ioctl_tiocsctty(rustix::stdio::stdin())?;
    Ok(())
}

pub fn install_test_script(path: impl AsRef<Path>, script: impl AsRef<[u8]>) {
    install_test_script_with_mode(path, script, 0o755);
}

/// A `/bin/sh` hook that runs `body` only where Shoal runs it as a hook. It
/// has run once outside one when this returns: macOS checks an executable on
/// its first run, which on a loaded machine can outlast a hook's time limit.
pub fn install_hook_script(path: impl AsRef<Path>, body: &str) {
    let path = path.as_ref();
    let guard = format!("[ -n \"${}\" ] || exit 0", crate::env::HOOK);
    install_test_script(path, format!("#!/bin/sh\n{guard}\n{body}"));
    let mut first_run = Command::new(path);
    let ran = isolate(&mut first_run, path.parent().unwrap()).output();
    crate::subprocess::checked_output(&path.display().to_string(), ran).unwrap();
}

/// The fixture is renamed over any earlier one, which may still be running.
pub fn install_test_script_with_mode(path: impl AsRef<Path>, script: impl AsRef<[u8]>, mode: u32) {
    use std::{io::Write as _, os::unix::fs::PermissionsExt as _};
    let path = std::path::absolute(path).unwrap();
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent).unwrap();
    // This process writes the staged file but never runs it.
    let mut staged = tempfile::NamedTempFile::new_in(parent).unwrap();
    staged.write_all(script.as_ref()).unwrap();
    fs::set_permissions(staged.path(), fs::Permissions::from_mode(mode)).unwrap();
    copy_in_child(staged.path(), &path);
}

/// A child process writes the copy. A test that forks while this binary holds a
/// file open for writing leaves the descriptor in its child until the child
/// execs, and running the file meanwhile fails with "Text file busy".
pub fn copy_in_child(source: &Path, destination: &Path) {
    let parent = destination.parent().unwrap();
    let staging = tempfile::tempdir_in(parent).unwrap();
    let fresh = staging.path().join("copy");
    let output = isolate(&mut Command::new("cp"), parent)
        .arg(source)
        .arg(&fresh)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "copy {} to {}: {}",
        source.display(),
        destination.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    fs::set_permissions(&fresh, fs::metadata(source).unwrap().permissions()).unwrap();
    fs::rename(&fresh, destination).unwrap();
}

/// Runs the `mkfifo` tool, since `rustix` makes no FIFO on Apple targets.
pub fn make_fifo(path: &Path) {
    let output = Command::new("mkfifo")
        .args(["-m", "600"])
        .arg(path)
        .output();
    shoal_subprocess::checked_output("mkfifo", output).unwrap();
}

/// The probe calls the system directly instead of Shoal's clone code, so a
/// broken clone never passes for a filesystem without cloning, and any failure
/// other than missing support fails the test.
pub fn native_cloning(dir: &Path) -> bool {
    let probe = tempfile::tempdir_in(dir).unwrap();
    let source = probe.path().join("source");
    fs::write(&source, "probe").unwrap();
    match clone_file(&source, &probe.path().join("clone")) {
        Ok(()) => true,
        Err(error) if cloning_unsupported(&error) => false,
        Err(error) => panic!("probe cloning in {}: {error}", dir.display()),
    }
}

#[cfg(target_os = "macos")]
fn clone_file(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt as _};
    let source = CString::new(source.as_os_str().as_bytes())?;
    let destination = CString::new(destination.as_os_str().as_bytes())?;
    // SAFETY: both arguments are NUL-terminated paths that outlive the call.
    match unsafe { libc::clonefile(source.as_ptr(), destination.as_ptr(), 0) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

#[cfg(target_os = "macos")]
fn cloning_unsupported(error: &std::io::Error) -> bool {
    rustix::io::Errno::from_io_error(error) == Some(rustix::io::Errno::NOTSUP)
}

#[cfg(target_os = "linux")]
fn clone_file(source: &Path, destination: &Path) -> std::io::Result<()> {
    let source = fs::File::open(source)?;
    let destination = fs::File::create(destination)?;
    rustix::fs::ioctl_ficlone(destination, source)?;
    Ok(())
}

/// The errors filesystems without reflinks give, as coreutils' `cp` reads
/// them. Containers refuse the ioctl with EPERM.
#[cfg(target_os = "linux")]
fn cloning_unsupported(error: &std::io::Error) -> bool {
    use rustix::io::Errno;
    Errno::from_io_error(error).is_some_and(|errno| {
        [
            Errno::OPNOTSUPP,
            Errno::NOTTY,
            Errno::NOSYS,
            Errno::INVAL,
            Errno::XDEV,
            Errno::PERM,
        ]
        .contains(&errno)
    })
}

pub fn working_directories() -> anyhow::Result<Vec<(u32, PathBuf)>> {
    Ok(crate::process::directories::working_directories()?
        .into_iter()
        .map(|process| (process.pid, process.path))
        .collect())
}

/// A test killed before it stops the command leaves nothing running.
pub fn until_tests_end() -> String {
    format!(
        "i=0; while [ $i -lt 600 ] && kill -0 {} 2>/dev/null; do sleep 1; i=$((i+1)); done",
        std::process::id()
    )
}

pub async fn assert_pending(future: impl std::future::Future) {
    tokio::pin!(future);
    std::future::poll_fn(|cx| {
        assert!(
            future.as_mut().poll(cx).is_pending(),
            "future completed before release"
        );
        std::task::Poll::Ready(())
    })
    .await;
}

pub struct Detached {
    pub shell: Identity,
    pub child: Identity,
}

impl Detached {
    /// `pids` must lie outside `dir`.
    pub async fn start(dir: &Path, pids: &Path) -> Self {
        let script = format!(
            "sh -c 'sleep 300 & echo $$ $! > {pids}.tmp; mv {pids}.tmp {pids}; wait' \
             >/dev/null 2>&1 &",
            pids = pids.display()
        );
        let status = isolated_command("sh", dir)
            .args(["-c", &script])
            .status()
            .await
            .unwrap();
        assert!(status.success());
        Self::recorded(pids).await
    }

    pub async fn recorded(pids: &Path) -> Self {
        // The shell writes the file once both run.
        stalls::guard("the detached shell's start", async {
            while !pids.exists() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await;
        let text = fs::read_to_string(pids).unwrap();
        let mut identities = text
            .split_whitespace()
            .map(|pid| identity::capture(pid.parse().unwrap()).unwrap().unwrap());
        Self {
            shell: identities.next().unwrap(),
            child: identities.next().unwrap(),
        }
    }
}

impl Drop for Detached {
    fn drop(&mut self) {
        for process in [&self.child, &self.shell] {
            let _ = identity::signal(process, identity::Signal::KILL);
        }
    }
}

pub struct Adopted {
    pub identity: Identity,
}

impl Adopted {
    /// `pid` must lie outside the directories a test looks for processes in.
    pub async fn start(dir: &Path, command: &str, env: &[(&str, &str)], pid: &Path) -> Self {
        let script = format!(
            "{command} >/dev/null 2>&1 & echo $! > {pid}.tmp; mv {pid}.tmp {pid}",
            pid = pid.display()
        );
        let status = isolated_command("sh", dir)
            .envs(env.iter().copied())
            .args(["-c", &script])
            .status()
            .await
            .unwrap();
        assert!(status.success());
        let pid: u32 = fs::read_to_string(pid).unwrap().trim().parse().unwrap();
        let adopted = Self {
            identity: identity::capture(pid).unwrap().unwrap(),
        };
        adopted.await_exec(&script).await;
        adopted
    }

    async fn await_exec(&self, script: &str) {
        // The fork execs the command at once.
        let guard = stalls::HangGuard::start(stalls::HANG_LIMIT);
        loop {
            let described = crate::process::described::describe(&[self.identity.pid]).unwrap();
            let command = &described[&self.identity.pid].command;
            if !command.ends_with(script) {
                return;
            }
            assert!(!guard.expired(), "{command} never ran its command");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }
}

impl Drop for Adopted {
    fn drop(&mut self) {
        let _ = identity::signal(&self.identity, identity::Signal::KILL);
    }
}

pub fn copy_test_binary(path: &Path) {
    copy_in_child(&std::env::current_exe().unwrap(), path);
}

/// `program` is a copy of this test binary, since its environment stays
/// readable once launchd adopts it, which a platform binary such as `sleep`
/// hides on macOS.
pub fn runs_until_stopped(program: &Path) -> String {
    format!("'{}' {}", program.display(), RUN_UNTIL_STOPPED.join(" "))
}

/// The command starts without a shell, so a survey never finds the shell, whose
/// environment macOS hides, in its place.
#[cfg(test)]
pub(crate) fn run_until_stopped_in(dir: &Path) -> tokio::process::Command {
    let program = std::env::current_exe().unwrap();
    let mut command = isolated_command(program.to_str().unwrap(), dir);
    command.args(RUN_UNTIL_STOPPED);
    command
}

const RUN_UNTIL_STOPPED: [&str; 3] = ["--exact", "helper_tests::run_until_stopped", "--ignored"];

/// Each crate whose tests use the helpers above and below defines these as the
/// `helper_tests` module at its root.
#[macro_export]
macro_rules! helper_tests {
    () => {
        #[test]
        #[ignore = "helper process tests start"]
        fn run_until_stopped() {
            std::thread::sleep(std::time::Duration::from_secs(300));
        }

        #[test]
        #[ignore = "helper child launched by ownership tests"]
        fn marked_child() {
            std::thread::sleep(std::time::Duration::from_secs(30));
        }

        #[test]
        #[ignore = "helper parent launched by usage tests"]
        fn starts_unmarked_child() {
            $crate::test_support::start_unmarked_child();
        }
    };
}

/// Starts a [`marked_child`] with a cleared environment, as a test starts its
/// daemon, writes its PID once it runs and exits once stdin closes, leaving
/// the child to launchd or init.
#[expect(
    clippy::zombie_processes,
    reason = "the child outlives this process, and launchd or init reaps it"
)]
pub fn start_unmarked_child() {
    use std::io::{Read as _, Write as _};
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(MARKED_CHILD)
        .env_clear()
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // The child prints libtest's header once it no longer shares this
    // process's memory, as `spawn_marked_child` waits for.
    child.stdout.take().unwrap().read_exact(&mut [0]).unwrap();
    let mut stdout = std::io::stdout();
    writeln!(stdout, "unmarked child {}", child.id()).unwrap();
    stdout.flush().unwrap();
    std::io::stdin().read_to_end(&mut Vec::new()).unwrap();
}

pub const HANDS_DOWN: &str = "SHOAL_TEST_HANDS_DOWN";

/// # Safety
/// Call before any other thread exists.
pub unsafe fn forget_inherited_repository() {
    for name in crate::env::git::REPOSITORY_ENV {
        // SAFETY: the caller guarantees no other thread reads the environment.
        unsafe { std::env::remove_var(name) };
    }
}

/// A test run from a Shoal agent or a runner's job would otherwise have its
/// fixtures' Git read the gate's URL rewrites.
///
/// # Safety
/// Call before any other thread exists.
pub unsafe fn forget_inherited_push_gate() {
    let env = crate::env::Environment::inherited();
    let changes =
        crate::env::git::gate::ungating(|_| None, |name| env.var_os(name).map(ToOwned::to_owned));
    for (name, value) in changes {
        // SAFETY: the caller guarantees no other thread reads the environment.
        match value {
            Some(value) => unsafe { std::env::set_var(name, value) },
            None => unsafe { std::env::remove_var(name) },
        }
    }
}

/// Marks the environment of what a test process starts once it has
/// [`forget_global_git_config`]: a helper of the same binary then keeps the
/// global config its test gave it.
const GLOBAL_GIT_CONFIG_FORGOTTEN: &str = "SHOAL_TEST_GLOBAL_GIT_CONFIG_FORGOTTEN";

/// Git and reads through gix would otherwise add the user's or runner's global
/// config to the fixtures' own, such as its URL rewrites.
///
/// # Safety
/// Call before any other thread exists.
pub unsafe fn forget_global_git_config() {
    if std::env::var_os(GLOBAL_GIT_CONFIG_FORGOTTEN).is_some() {
        return;
    }
    // SAFETY: the caller guarantees no other thread reads the environment.
    unsafe {
        std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
        std::env::set_var(GLOBAL_GIT_CONFIG_FORGOTTEN, "1");
    }
}

/// The repository variables a Git hook or `git rebase --exec` running the tests
/// exports would make the Git the code under test starts work in that
/// repository instead of the fixtures'.
#[macro_export]
macro_rules! prepare_test_process {
    () => {
        #[used]
        #[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
        #[cfg_attr(
            target_vendor = "apple",
            unsafe(link_section = "__DATA,__mod_init_func")
        )]
        static PREPARE_TEST_PROCESS: extern "C" fn() = {
            extern "C" fn prepare() {
                // SAFETY: constructors run before `main` starts any thread.
                unsafe {
                    $crate::test_support::forget_inherited_repository();
                    $crate::test_support::forget_inherited_push_gate();
                    $crate::test_support::forget_global_git_config();
                    $crate::test_support::stop_git_at_temporary_directories();
                    $crate::test_support::run_developer_tools_directly();
                }
                let env = $crate::env::Environment::inherited();
                let hands_down = env.is_set($crate::test_support::HANDS_DOWN);
                $crate::env::git::keep_environment(&env, hands_down);
                $crate::build::keep_user_files_choice(&env);
            }
            prepare
        };
    };
}

/// It carries no Shoal identity but the one the test gives it.
pub fn marked_child() -> tokio::process::Command {
    let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
    command.args(MARKED_CHILD);
    without_runner_identity(command.as_std_mut());
    command
}

const MARKED_CHILD: [&str; 3] = ["--exact", "helper_tests::marked_child", "--ignored"];

/// A [`start_unmarked_child`] parent, which runs until its stdin closes.
pub fn unmarked_child_parent() -> tokio::process::Command {
    let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "helper_tests::starts_unmarked_child",
            "--ignored",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true);
    without_runner_identity(command.as_std_mut());
    command
}

/// The runner's identity would make what it starts the runner's space's rather
/// than the test's.
pub fn unmarked(program: &str) -> Command {
    let mut command = Command::new(program);
    without_runner_identity(&mut command);
    command
}

/// A process that runs until the test drops its `Child` or kills it, however
/// long the test takes: `cat` reads a pipe that closes with the `Child`.
pub fn held_child() -> tokio::process::Command {
    let mut command = tokio::process::Command::new("cat");
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .kill_on_drop(true);
    command
}

/// Fails with how a [`held_child`] ended, such as by a signal from outside
/// the test, if it no longer runs.
pub fn assert_held(child: &mut tokio::process::Child) {
    if let Some(status) = child.try_wait().unwrap() {
        panic!("the held child ended with {status}");
    }
}

const IDENTITY: [&str; 3] = [
    crate::env::EXECUTION_ID,
    crate::env::SPACE,
    crate::env::ONESHOT_RUN,
];

/// Tests drop the runner's identity, so they behave the same inside and outside
/// a workspace.
fn without_runner_identity(command: &mut Command) {
    let set: Vec<_> = command
        .get_envs()
        .map(|(name, _)| name.to_owned())
        .collect();
    for name in IDENTITY {
        if !set.iter().any(|set| set == name) {
            command.env_remove(name);
        }
    }
}

/// Linux resumes a `posix_spawn` caller before the child leaves the caller's
/// memory, so until then the child's environment reads as the caller's. The
/// helper prints libtest's header only after that. The child keeps its output's
/// read end, so the helper's later writes still succeed.
pub fn spawn_marked_child(command: &mut tokio::process::Command) -> tokio::process::Child {
    use std::io::Read as _;
    let mut child = command
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap().into_owned_fd().unwrap();
    let mut stdout = std::process::ChildStdout::from(stdout);
    stdout.read_exact(&mut [0]).unwrap();
    child.stdout = Some(tokio::process::ChildStdout::from_std(stdout).unwrap());
    child
}

/// Dropping it kills the group, so neither the process nor what it started
/// outlives a test that fails or times out.
pub struct ProcessGroup {
    leader: std::process::Child,
    /// Once the leader is reaped, its ID may name another group.
    reaped: bool,
}

impl ProcessGroup {
    pub fn spawn(command: &mut Command) -> Self {
        use std::os::unix::process::CommandExt as _;
        without_runner_identity(command);
        Self {
            leader: command.process_group(0).spawn().unwrap(),
            reaped: false,
        }
    }

    pub fn id(&self) -> u32 {
        self.leader.id()
    }

    pub fn wait(&mut self) -> std::io::Result<std::process::ExitStatus> {
        let status = self.leader.wait()?;
        self.reaped = true;
        Ok(status)
    }

    pub fn kill(self) {
        drop(self);
    }
}

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }
        // The unreaped leader keeps its group's ID from naming another.
        if let Some(group) = crate::process::pid(self.leader.id()) {
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
        let _ = self.leader.wait();
    }
}

pub fn isolated_command(program: &str, dir: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    isolate(command.as_std_mut(), dir);
    command.kill_on_drop(true);
    command
}

/// From 0.46 a new home opens a floating setup wizard where Zellij finds a
/// desktop, which refuses splits while it shows and keeps a session whose panes
/// have closed.
pub fn decline_zellij_setup(home: &Path) {
    for data in [
        ".local/share/zellij",
        "Library/Application Support/org.Zellij-Contributors.Zellij",
    ] {
        let data = home.join(data);
        fs::create_dir_all(&data).unwrap();
        fs::write(
            data.join("desktop_integration.json"),
            r#"{"flags": ["SetupNeverShow"]}"#,
        )
        .unwrap();
    }
}

pub fn happy_message(variant: &str, key: &[u8], content: &[u8]) -> serde_json::Value {
    let plaintext = match variant {
        "legacy" => {
            use crypto_secretbox::{
                XSalsa20Poly1305,
                aead::{Aead, KeyInit},
            };
            let (nonce, ciphertext) = content.split_at(24);
            XSalsa20Poly1305::new_from_slice(key)
                .unwrap()
                .decrypt(nonce.into(), ciphertext)
                .unwrap()
        }
        "dataKey" => {
            use aes_gcm::{
                Aes256Gcm,
                aead::{Aead, KeyInit},
            };
            let (version, bundle) = content.split_first().unwrap();
            assert_eq!(*version, 0);
            let (nonce, ciphertext) = bundle.split_at(12);
            Aes256Gcm::new_from_slice(key)
                .unwrap()
                .decrypt(nonce.try_into().unwrap(), ciphertext)
                .unwrap()
        }
        _ => panic!("unknown Happy encryption variant {variant}"),
    };
    serde_json::from_slice(&plaintext).unwrap()
}
