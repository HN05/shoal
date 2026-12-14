//! The simulators a run boots, as `ps` lists their processes: each booted
//! device runs under a `launchd_sim` of its own, whose arguments name the
//! device's folder.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::Result;

use crate::build_tools::MemoryOutside;

/// The arguments `ps` lists each process with, its memory in KiB.
const LISTING: [&str; 2] = ["-axo", "pid=,ppid=,rss=,command="];

/// Follows the simulators booted after a run began. One that another run
/// boots meanwhile counts too, which errs high.
pub(super) struct Booted {
    before: BTreeSet<String>,
}

impl Booted {
    /// None off macOS, where no simulator runs, or where `ps` fails.
    pub(super) fn from_now() -> Option<Self> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let before = simulators(&list().ok()?).into_keys().collect();
        Some(Self { before })
    }
}

impl MemoryOutside for Booted {
    fn read(&mut self) -> Result<u64> {
        let booted = simulators(&list()?).into_iter();
        let since = booted.filter(|(device, _)| !self.before.contains(device));
        Ok(since.map(|(_, bytes)| bytes).sum())
    }
}

fn list() -> Result<String> {
    let program = crate::tools::Tool::Ps.program();
    let output = std::process::Command::new(program).args(LISTING).output();
    shoal_subprocess::checked_output(program, output)
}

struct Process<'a> {
    pid: u32,
    parent: u32,
    kib: u64,
    command: &'a str,
}

impl<'a> Process<'a> {
    fn parse(line: &'a str) -> Option<Self> {
        let (pid, rest) = field(line)?;
        let (parent, rest) = field(rest)?;
        let (kib, command) = field(rest)?;
        Some(Self {
            pid: pid.parse().ok()?,
            parent: parent.parse().ok()?,
            kib: kib.parse().ok()?,
            command,
        })
    }
}

/// The first word of `text` and what follows it.
fn field(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start();
    let end = text.find(char::is_whitespace)?;
    Some((&text[..end], text[end..].trim_start()))
}

/// Each booted simulator's device folder with what its processes hold, in
/// bytes, from `listing`, as `ps` prints it with [`LISTING`].
fn simulators(listing: &str) -> BTreeMap<String, u64> {
    let processes: Vec<Process> = listing.lines().filter_map(Process::parse).collect();
    let mut children: HashMap<u32, Vec<&Process>> = HashMap::new();
    for process in &processes {
        children.entry(process.parent).or_default().push(process);
    }
    let mut booted = BTreeMap::new();
    for process in &processes {
        if let Some(device) = launched_device(process.command) {
            *booted.entry(device.to_owned()).or_default() += tree_bytes(process, &children);
        }
    }
    booted
}

fn tree_bytes(root: &Process, children: &HashMap<u32, Vec<&Process>>) -> u64 {
    let mut kib = 0;
    let mut pending = vec![root];
    while let Some(process) = pending.pop() {
        kib += process.kib;
        let below = children.get(&process.pid).into_iter().flatten();
        pending.extend(below.filter(|child| child.pid != process.pid));
    }
    kib * 1024
}

/// The device folder a `launchd_sim` command names, under CoreSimulator's
/// `Devices` or the test clones' `XCTestDevices`. Its program's path can
/// hold spaces, as a runtime's `iOS 18.0.simruntime` does.
fn launched_device(command: &str) -> Option<&str> {
    let (program, arguments) = command.split_once("launchd_sim")?;
    let launchd = (program.is_empty() || program.ends_with('/'))
        && (arguments.is_empty() || arguments.starts_with(' '));
    if !launchd {
        return None;
    }
    let mut folders = arguments.split('/');
    folders.find(|folder| *folder == "Devices" || *folder == "XCTestDevices")?;
    folders.next().filter(|device| !device.is_empty())
}

#[cfg(test)]
mod tests;
