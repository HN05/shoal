//! The simulators a run boots, as `ps` lists their processes: each booted
//! device runs under a `launchd_sim` of its own, whose arguments name the
//! device's folder. Each process holds its physical footprint, which
//! counts compressed and swapped pages that `ps`'s resident size leaves out.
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
        Ok(since
            .map(|(_, processes)| held(&processes, footprint))
            .sum())
    }
}

fn footprint(pid: u32) -> Option<u64> {
    let reading = crate::process::usage::read(pid).ok().flatten();
    reading.map(|reading| reading.memory)
}

/// What `processes` hold by `footprint`, or by their resident size where
/// it does not read, as for a process that ended since `ps` listed it.
fn held(processes: &[Member], footprint: impl Fn(u32) -> Option<u64>) -> u64 {
    (processes.iter())
        .map(|member| footprint(member.pid).unwrap_or(member.resident))
        .sum()
}

fn list() -> Result<String> {
    let program = crate::tools::Tool::Ps.program();
    let output = std::process::Command::new(program).args(LISTING).output();
    shoal_subprocess::checked_output(program, output)
}

/// A process of a simulator, with its resident size in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Member {
    pid: u32,
    resident: u64,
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

/// Each booted simulator's device folder with the processes of its
/// `launchd_sim`'s tree, from `listing`, as `ps` prints it with [`LISTING`].
fn simulators(listing: &str) -> BTreeMap<String, Vec<Member>> {
    let processes: Vec<Process> = listing.lines().filter_map(Process::parse).collect();
    let mut children: HashMap<u32, Vec<&Process>> = HashMap::new();
    for process in &processes {
        children.entry(process.parent).or_default().push(process);
    }
    let mut booted = BTreeMap::new();
    for process in &processes {
        if let Some(device) = launched_device(process.command) {
            let members = tree(process, &children);
            booted
                .entry(device.to_owned())
                .or_insert_with(Vec::new)
                .extend(members);
        }
    }
    booted
}

fn tree(root: &Process, children: &HashMap<u32, Vec<&Process>>) -> Vec<Member> {
    let mut members = Vec::new();
    let mut pending = vec![root];
    while let Some(process) = pending.pop() {
        members.push(Member {
            pid: process.pid,
            resident: process.kib * 1024,
        });
        let below = children.get(&process.pid).into_iter().flatten();
        pending.extend(below.filter(|child| child.pid != process.pid));
    }
    members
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
