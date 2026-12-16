use super::{
    super::{
        marks::{Evidence, Observed, Visibility, settle},
        nul_separated,
    },
    Identity, Lineage, Runs, Stat, pids, process_record, record_unavailable, runs_as, stat_lineage,
};
use crate::protocol::timing;
use anyhow::Result;
use rustix::fs::{Mode, OFlags, fstat, open, openat};
use std::{fs::File, io::Read, os::fd::OwnedFd, time::Instant};

pub(in crate::process::identity) fn observe_all(mut record: impl FnMut(Observed)) -> Result<()> {
    let user = rustix::process::geteuid().as_raw();
    let deadline = Instant::now() + timing::PROCESS_SETTLE_TIMEOUT;
    for pid in pids()? {
        let pid = pid?;
        if pid <= 1 || pid == std::process::id() {
            continue;
        }
        if let Some(directory) = Process::open(pid)?
            && let Some(process) = directory.observe(user, deadline)?
        {
            record(process);
        }
    }
    Ok(())
}

// Linux keeps an open /proc/<pid> directory tied to the original process.
// A lookup after the kernel reuses the PID cannot reach its new owner.
struct Process {
    pid: u32,
    directory: OwnedFd,
}

impl Process {
    fn open(pid: u32) -> Result<Option<Self>> {
        let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
        match open(format!("/proc/{pid}"), flags, Mode::empty()) {
            Ok(directory) => Ok(Some(Self { pid, directory })),
            Err(errno) if record_unavailable(errno) => Ok(None),
            Err(errno) => Err(errno.into()),
        }
    }

    fn observe(&self, user: u32, deadline: Instant) -> Result<Option<Observed>> {
        let Some(runs) = self.runs(user)? else {
            return Ok(None);
        };
        let Some(lineage) = self.lineage()? else {
            return Ok(None);
        };
        let evidence = match runs {
            Runs::Elevated => Evidence::Elevated,
            Runs::AsUser => {
                let Some(evidence) = self.evidence(&lineage.identity, deadline)? else {
                    return Ok(None);
                };
                evidence
            }
        };
        Ok(Some(Observed { lineage, evidence }))
    }

    fn runs(&self, user: u32) -> Result<Option<Runs>> {
        runs_as(self.pid, user, fstat(&self.directory), || {
            process_record(self.read("status"))
        })
    }

    fn lineage(&self) -> Result<Option<Lineage>> {
        let Some(record) = process_record(self.read("stat"))? else {
            return Ok(None);
        };
        let stat = Stat::parse(self.pid, &record);
        if stat.exited()? {
            return Ok(None);
        }
        Ok(Some(stat_lineage(self.pid, &stat)?))
    }

    fn evidence(&self, identity: &Identity, deadline: Instant) -> Result<Option<Evidence>> {
        let visible = settle(self.pid, deadline, || self.environment(identity))?;
        Ok(match visible {
            Visibility::Environment(evidence) => Some(evidence),
            Visibility::Empty => Some(Evidence::Unmarked),
            Visibility::Unreadable => Some(Evidence::Unreadable),
            Visibility::Gone => None,
        })
    }

    fn environment(&self, identity: &Identity) -> Result<Visibility<Evidence>> {
        let Ok(bytes) = self.read("environ") else {
            return Visibility::Unreadable.checked(identity);
        };
        let mut entries = nul_separated(&bytes)
            .filter(|entry| !entry.is_empty())
            .peekable();
        if entries.peek().is_none() {
            return Visibility::Empty.checked(identity);
        }
        Ok(Visibility::Environment(Evidence::read(entries)))
    }

    fn read(&self, name: &str) -> std::io::Result<Vec<u8>> {
        let flags = OFlags::RDONLY | OFlags::CLOEXEC;
        let fd = openat(&self.directory, name, flags, Mode::empty())?;
        let mut bytes = Vec::new();
        File::from(fd).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests;
