//! Same-user process ownership for cooperative recovery: identifying,
//! signalling and following processes through the records of the platform
//! back end it selects. Never expose process environments; only the
//! explicit execution marker, ancestor PIDs, scoped ancestors' state
//! directories, the working directories of a space's untracked processes and
//! the programs processes run leave this module, and the command lines
//! [`details`] reads.
use crate::protocol::timing;
use anyhow::{Context, Result, bail, ensure};
pub use rustix::process::Signal;
use rustix::{
    io::Errno,
    process::{kill_process, test_kill_process_group},
};
use shoal_ids::execution_ids::ExecutionId;
pub use shoal_protocol::processes::Identity;
use std::{
    collections::HashSet, ffi::OsStr, os::unix::ffi::OsStrExt, path::PathBuf, time::Duration,
};

pub use agent_trees::AgentTrees;
#[cfg(test)]
pub(crate) use attribution::OwnedProcess;
pub use attribution::Scan;
#[cfg(any(test, feature = "test-support"))]
pub use attribution::Unattributed;
pub(crate) use attribution::stays_unattributed;
pub use inventories::Inventories;
#[cfg(target_os = "linux")]
pub(super) use linux::{process_record_unavailable, stat, ticks_per_second};
#[cfg(target_os = "macos")]
pub(super) use macos::{parent, pid_info};
use marks::left_execution;
pub(crate) use marks::started_with;
pub(crate) use platform::executable;

/// The NUL-terminated entries of a record such as a process's environment,
/// the last one unterminated when `bytes` does not end in a NUL, as
/// `bytes.split(|b| *b == 0)` gives them.
fn nul_separated(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = Some(bytes);
    std::iter::from_fn(move || {
        let bytes = rest?;
        let Some(end) = find_nul(bytes) else {
            rest = None;
            return Some(bytes);
        };
        rest = Some(&bytes[end + 1..]);
        Some(&bytes[..end])
    })
}

/// Where the first NUL of `bytes` is. Inventories read every process's
/// environment, so the C library's `memchr` looks for it, which unlike a
/// byte-by-byte scan stays fast in a build without optimizations.
fn find_nul(bytes: &[u8]) -> Option<usize> {
    // SAFETY: memchr reads only the `bytes.len()` bytes `bytes` points to.
    let found = unsafe { libc::memchr(bytes.as_ptr().cast(), 0, bytes.len()) };
    (!found.is_null()).then(|| found as usize - bytes.as_ptr() as usize)
}

pub(crate) fn waiting_hook(process: &Identity) -> bool {
    started_with(process, crate::env::WAITING_HOOK)
}

/// Deeper chains are not plausible process trees; stop rather than loop.
const MAX_ANCESTRY: usize = 64;

pub trait IdentityExt {
    /// The unique ID that live processes' parent links can name: one recorded
    /// in this boot.
    fn lineage_root(&self) -> Option<u64>;

    /// Whether the process ran in an earlier boot, so it has ended. One whose
    /// record does not name its boot may run in this one.
    fn of_earlier_boot(&self) -> bool;

    #[cfg(any(test, feature = "test-support"))]
    fn recorded_in(self, boot: &str) -> Self;
}

impl IdentityExt for Identity {
    fn lineage_root(&self) -> Option<u64> {
        let unique = self.unique.as_ref()?;
        (Some(&unique.boot) == platform::boot_session()).then_some(unique.id)
    }

    fn of_earlier_boot(&self) -> bool {
        platform::recorded_boot(self)
            .zip(platform::current_boot())
            .is_some_and(|(then, now)| then != now)
    }

    #[cfg(any(test, feature = "test-support"))]
    fn recorded_in(self, boot: &str) -> Self {
        platform::recorded_in(self, boot)
    }
}

/// A process's identity and its parent's unique ID, which the kernel keeps
/// after the parent exits and launchd adopts the process, until the process
/// replaces its image.
#[cfg_attr(test, derive(Clone))]
struct Lineage {
    identity: Identity,
    unique: Option<u64>,
    parent: Option<u64>,
    /// Read with the identity, so it names this process's parent.
    parent_pid: u32,
    /// Launchd adopted it when its parent exited, rather than starting it,
    /// or on Linux its parent is the subreaper that adopts orphans.
    adopted: bool,
}

impl Lineage {
    /// Its parent exited and launchd, init or a subreaper adopted it. Linux
    /// cannot tell their own children from adopted ones, so all of them count.
    fn detached(&self) -> bool {
        self.adopted || (platform::INIT_CHILDREN_DETACHED && self.parent_pid == 1)
    }

    /// Count it adopted when its parent is `subreaper`, which takes orphans
    /// in init's place.
    fn note_subreaper(&mut self, subreaper: Option<u32>) {
        self.adopted |= subreaper == Some(self.parent_pid);
    }

    /// Whether `parent`, observed after this process, is the process it was
    /// forked from rather than a later one reusing its PID: that one is born
    /// after this process and has another unique ID.
    fn forked_from(&self, parent: &Lineage) -> bool {
        self.identity.not_older_than(&parent.identity)
            && match (self.parent, parent.unique) {
                (Some(link), Some(unique)) => link == unique,
                _ => true,
            }
    }
}

pub fn capture(pid: u32) -> Result<Option<Identity>> {
    Ok(lineage(pid)?.map(|lineage| lineage.identity))
}

fn lineage(pid: u32) -> Result<Option<Lineage>> {
    ensure!(pid > 1 && pid <= i32::MAX as u32, "invalid process ID");
    platform::lineage(pid)
}

pub(crate) fn children() -> Result<Vec<u32>> {
    platform::children(std::process::id())
}

/// This process's ancestors, nearest first, until init or a reparented
/// (daemonized) process ends the chain.
pub(crate) fn ancestors() -> impl Iterator<Item = u32> {
    std::iter::successors(Some(std::os::unix::process::parent_id()), |pid| {
        platform::parent(*pid)
    })
    .take_while(|pid| *pid > 1)
    .take(MAX_ANCESTRY)
}

/// State directories of this process's ancestors that started with workspace
/// scope, nearest first. Ancestors keep their initial environment when a
/// descendant clears its own. Unreadable ancestors are skipped, so this is
/// cooperative, not a boundary.
pub(crate) fn scoped_ancestor_state_dirs() -> Vec<PathBuf> {
    let token = format!("{}=", crate::env::SCOPE_TOKEN).into_bytes();
    let state = format!("{}=", crate::env::STATE_DIR).into_bytes();
    ancestors()
        .filter_map(|pid| platform::environment(pid).ok())
        .filter(|environment| environment.iter().any(|entry| entry.starts_with(&token)))
        .filter_map(|environment| {
            environment
                .iter()
                .find_map(|entry| entry.strip_prefix(state.as_slice()))
                .map(|dir| PathBuf::from(OsStr::from_bytes(dir)))
        })
        .collect()
}

pub fn alive(identity: &Identity) -> Result<bool> {
    Ok(capture(identity.pid)?.as_ref() == Some(identity))
}

/// Wait until `identity` no longer runs, checking every `interval`, for a
/// process this one did not start and so cannot reap.
pub async fn exited(identity: &Identity, interval: Duration) {
    while alive(identity).unwrap_or(true) {
        tokio::time::sleep(interval).await;
    }
}

/// Programs serving terminal sessions, which hold almost no memory of their
/// own and whose sessions outlive what started them.
const TERMINAL_SERVERS: [&str; 5] = ["zmx", "tmux", "zellij", "screen", "herdr"];

pub(crate) fn serves_terminals(program: &std::path::Path) -> bool {
    (program.file_name().and_then(OsStr::to_str))
        .is_some_and(|name| TERMINAL_SERVERS.contains(&name))
}

pub fn runs_terminal_server(process: &Identity) -> bool {
    executable(process.pid).is_some_and(|program| serves_terminals(&program))
}

pub fn parent_of(identity: &Identity) -> Option<u32> {
    if !alive(identity).unwrap_or(false) {
        return None;
    }
    platform::parent(identity.pid)
}

pub(super) fn own_child_above(pid: u32) -> Option<u32> {
    let this = std::process::id();
    let mut current = pid;
    for _ in 0..MAX_ANCESTRY {
        let parent = platform::parent(current)?;
        if parent == this {
            return Some(current);
        }
        if parent <= 1 {
            return None;
        }
        current = parent;
    }
    None
}

pub(crate) async fn exited_by(targets: &[Identity], deadline: tokio::time::Instant) {
    while tokio::time::Instant::now() < deadline
        && targets.iter().any(|process| alive(process).unwrap_or(true))
    {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

pub fn group_of(identity: &Identity) -> Option<u32> {
    if !alive(identity).unwrap_or(false) {
        return None;
    }
    // Reading a process group sends no signal.
    let group = rustix::process::getpgid(Some(super::pid(identity.pid)?)).ok()?;
    u32::try_from(group.as_raw_pid()).ok()
}

/// Whether the process `identity` names has exited without its parent
/// reaping it yet, so its CPU time has not reached the parent's.
pub fn unreaped(identity: &Identity) -> Result<bool> {
    ensure!(
        identity.pid > 1 && identity.pid <= i32::MAX as u32,
        "invalid process ID"
    );
    platform::unreaped(identity)
}

pub fn signal(identity: &Identity, signal: Signal) -> Result<()> {
    ensure!(
        identity.pid != std::process::id(),
        "refusing to signal the daemon itself"
    );
    if alive(identity)? {
        // Signal only the individual PID whose UID and birth time were checked.
        // This is cooperative recovery, not a race-free hostile-process boundary.
        let pid = super::pid(identity.pid).context("process ID out of range")?;
        match kill_process(pid, signal) {
            Ok(()) | Err(Errno::SRCH) => {}
            Err(error) => bail!("signal owned process: {error}"),
        }
    }
    Ok(())
}

fn descends_from_detached<'a>(
    lineage: &'a Lineage,
    among: impl Fn(u32) -> Option<&'a Lineage>,
) -> bool {
    let mut current = lineage;
    for _ in 0..MAX_ANCESTRY {
        if current.detached() {
            return true;
        }
        match among(current.parent_pid) {
            Some(parent) if current.forked_from(parent) => current = parent,
            _ => return false,
        }
    }
    false
}

struct Listed {
    pid: u32,
    runs: Runs,
    group: u32,
    parent: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Runs {
    AsUser,
    /// A setuid program this user started, such as `login`, runs as another
    /// user.
    Elevated,
}

impl Runs {
    fn of(user: u32, uid: u32, real_uid: u32) -> Option<Self> {
        if uid == user {
            Some(Self::AsUser)
        } else if real_uid == user {
            Some(Self::Elevated)
        } else {
            None
        }
    }
}

/// Inventories run often, and spawning `ps` for each cost more than all the
/// reads it saves.
fn listed() -> Result<Vec<Listed>> {
    let mut listed = platform::listed()?;
    listed.retain(|process| process.pid > 1 && process.pid != std::process::id());
    Ok(listed)
}
pub fn group_processes(group: u32) -> Result<Vec<Identity>> {
    let members = platform::group_members(group)?;
    Ok((members.into_iter())
        .filter_map(|pid| capture(pid).ok().flatten())
        .collect())
}

pub fn tree_processes(root: u32) -> Result<Vec<Identity>> {
    Ok((tree(root)?.into_iter())
        .filter_map(|pid| capture(pid).ok().flatten())
        .collect())
}

/// `root` and the processes below it, each before the processes below it,
/// none once `root` ended. A reading of the tree in this order counts a
/// child that its parent reaps meanwhile once: in the parent's reaped time
/// only when the child itself is gone.
pub(crate) fn tree(root: u32) -> Result<Vec<u32>> {
    let rows = list_same_user()?;
    if !rows.iter().any(|(pid, _, _)| *pid == root) {
        return Ok(Vec::new());
    }
    Ok(top_down(root, &rows))
}

/// `root` and the processes `rows` puts below it, each after its parent.
fn top_down(root: u32, rows: &[(u32, u32, u32)]) -> Vec<u32> {
    let mut order = vec![root];
    let mut next = 0;
    while let Some(&parent) = order.get(next) {
        let children = (rows.iter())
            .filter(|(pid, _, of)| *of == parent && *pid != parent)
            .map(|(pid, _, _)| *pid);
        order.extend(children);
        next += 1;
    }
    order
}

pub(crate) fn works_in(identity: &Identity, directory: &std::path::Path) -> Result<bool> {
    let Some(working) = platform::working_directory(identity.pid) else {
        return Ok(false);
    };
    // The PID may have gone to another process since the read.
    Ok(working.starts_with(directory) && alive(identity)?)
}

enum Image {
    Settled,
    /// Replacing its image: the new environment is not published yet. Only
    /// Linux exposes it.
    #[cfg_attr(
        target_os = "macos",
        expect(dead_code, reason = "macOS never constructs it")
    )]
    Loading,
    Ended,
}

pub(crate) trait IdentityAge {
    fn not_older_than(&self, wrapper: &Identity) -> bool;
}

impl IdentityAge for Identity {
    fn not_older_than(&self, wrapper: &Identity) -> bool {
        let Some(own) = self.birth.rsplit_once(':') else {
            return true;
        };
        let Some(other) = wrapper.birth.rsplit_once(':') else {
            return true;
        };
        platform::born_not_before(own, other)
    }
}

/// Wait until no process of process group `group` remains. A leader may
/// exit before its descendants finish their signal handlers.
pub async fn group_exited(group: u32) -> Result<()> {
    while group_alive(group).await? {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    Ok(())
}

/// Whether a live process of this user remains in process group `group`.
/// Zombies, which can no longer clean up, do not count. It lists processes
/// natively instead of running `ps`, so frequent checks stay cheap.
pub async fn group_alive(group: u32) -> Result<bool> {
    ensure!(
        group > 1 && group <= i32::MAX as u32,
        "invalid process group"
    );
    tokio::task::spawn_blocking(move || {
        // Signal 0 only checks whether the group has members it may signal,
        // so a group with none of this user's processes fails.
        let leader = super::pid(group).context("invalid process group")?;
        if test_kill_process_group(leader).is_err() {
            return Ok(false);
        }
        for pid in platform::group_members(group)? {
            if capture(pid)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    })
    .await
    .context("process group worker failed")?
}

/// A live, identity-verified leader establishes ownership of its group and
/// current descendants (including children that started another session).
/// After it exits, its lineage still establishes ownership of the processes
/// descending from it through live parents, except those below a process
/// whose own environment lacks the marker of `execution`, such as a demo the
/// command started. Without that proof, group members are candidates only and
/// must not be killed. Neither is ever a process that `agents` tell belongs
/// to another agent than the one `wrapper`, the execution's, runs.
pub(crate) async fn related(
    child: Option<&Identity>,
    group: Option<u32>,
    execution: Option<&ExecutionId>,
    agents: &AgentTrees,
    wrapper: Option<&Identity>,
) -> Result<(Vec<Identity>, Vec<Identity>)> {
    let Some(group) = group else {
        return Ok((vec![], vec![]));
    };
    let rows = same_user_processes().await?;
    let live = child.map(alive).transpose()?.unwrap_or(false);
    let mut pids: HashSet<u32> = rows
        .iter()
        .filter(|(_, pgid, _)| *pgid == group)
        .map(|(pid, _, _)| *pid)
        .collect();
    if live {
        pids.insert(child.unwrap().pid);
        pids = descendants(pids, &rows);
    }
    let agents = agents.as_listed(&rows);
    let others = agents.besides(wrapper);
    pids.retain(|pid| !others.run(*pid));
    let identities = pids
        .into_iter()
        .map(capture)
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect();
    if live && child.map(alive).transpose()?.unwrap_or(false) {
        return Ok((identities, vec![]));
    }
    let Some(root) = child.and_then(Identity::lineage_root) else {
        return Ok((vec![], identities));
    };
    let (execution, foreign) = (execution.cloned(), agents.others(wrapper));
    let lineage =
        tokio::task::spawn_blocking(move || descended_from(root, &rows, execution, &foreign))
            .await
            .context("process lineage worker failed")??;
    let candidates = identities
        .into_iter()
        .filter(|identity| !lineage.contains(identity))
        .collect();
    Ok((lineage, candidates))
}

async fn same_user_processes() -> Result<Vec<(u32, u32, u32)>> {
    tokio::task::spawn_blocking(list_same_user)
        .await
        .context("process listing worker failed")?
}

pub(super) fn same_user_pids() -> Result<Vec<u32>> {
    Ok(list_same_user()?
        .into_iter()
        .map(|(pid, _, _)| pid)
        .collect())
}

pub(crate) fn programs() -> Result<Vec<PathBuf>> {
    Ok(same_user_pids()?
        .into_iter()
        .filter_map(executable)
        .collect())
}

fn list_same_user() -> Result<Vec<(u32, u32, u32)>> {
    Ok(listed()?
        .into_iter()
        .filter(|process| process.runs == Runs::AsUser)
        .map(|process| (process.pid, process.group, process.parent))
        .collect())
}

fn descendants(mut pids: HashSet<u32>, rows: &[(u32, u32, u32)]) -> HashSet<u32> {
    loop {
        let previous = pids.len();
        for (pid, _, parent) in rows {
            if pids.contains(parent) {
                pids.insert(*pid);
            }
        }
        if pids.len() == previous {
            return pids;
        }
    }
}

fn descended_from(
    root: u64,
    rows: &[(u32, u32, u32)],
    execution: Option<ExecutionId>,
    foreign: &[Identity],
) -> Result<Vec<Identity>> {
    let mut lineages = Vec::new();
    for (pid, _, _) in rows {
        lineages.extend(lineage(*pid)?);
    }
    let deadline = std::time::Instant::now() + timing::PROCESS_SETTLE_TIMEOUT;
    lineage_descendants(root, lineages, |identity| {
        Ok(foreign.contains(identity)
            || match &execution {
                Some(execution) => left_execution(identity, execution, deadline)?,
                None => false,
            })
    })
}

/// A parent's unique ID is lower than its children's, since the kernel
/// assigns them in order, so one pass in that order finds every descendant.
/// A descendant that `left` names is left out with its own descendants.
fn lineage_descendants(
    root: u64,
    lineages: Vec<Lineage>,
    left: impl FnMut(&Identity) -> Result<bool>,
) -> Result<Vec<Identity>> {
    descendants_of(HashSet::from([root]), lineages, left)
}

fn descendants_of(
    roots: HashSet<u64>,
    mut lineages: Vec<Lineage>,
    mut left: impl FnMut(&Identity) -> Result<bool>,
) -> Result<Vec<Identity>> {
    lineages.sort_by_key(|lineage| lineage.unique);
    let mut ancestors = roots;
    let mut found = Vec::new();
    for lineage in lineages {
        let (Some(unique), Some(parent)) = (lineage.unique, lineage.parent) else {
            continue;
        };
        if ancestors.contains(&parent) && !left(&lineage.identity)? {
            ancestors.insert(unique);
            found.push(lineage.identity);
        }
    }
    Ok(found)
}

/// Kill `targets` without waiting for their ends.
pub fn kill_verified(targets: &[Identity]) -> Result<()> {
    (targets.iter()).try_for_each(|identity| signal(identity, Signal::KILL))
}

pub async fn stop_verified(targets: &[Identity]) -> Result<()> {
    for identity in targets {
        signal(identity, Signal::TERM)?;
    }
    if targets.is_empty() {
        return Ok(());
    }
    let deadline = tokio::time::Instant::now() + timing::PROCESS_TERM_GRACE;
    while tokio::time::Instant::now() < deadline && targets.iter().any(|p| alive(p).unwrap_or(true))
    {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for identity in targets {
        signal(identity, Signal::KILL)?;
    }
    let deadline = tokio::time::Instant::now() + timing::PROCESS_KILL_WAIT;
    while tokio::time::Instant::now() < deadline && targets.iter().any(|p| alive(p).unwrap_or(true))
    {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    for identity in targets {
        ensure!(!alive(identity)?, "owned PID {} did not stop", identity.pid);
    }
    Ok(())
}

mod agent_trees;
mod attribution;
pub mod details;
mod inventories;
mod marks;
mod members;
mod owners;
pub mod spaces;
#[cfg(test)]
mod tests;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
