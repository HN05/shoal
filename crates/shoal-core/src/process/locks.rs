//! The kernel's table of file locks, which names the process holding each
//! lock and the processes blocked on it. Only Linux has one, in
//! `/proc/locks`.
use anyhow::Result;

/// A lock some process waits for, with the processes holding it and those
/// blocked on it, by PID as the table names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contended {
    pub device: String,
    pub inode: u64,
    pub holders: Vec<u32>,
    pub waiters: Vec<u32>,
}

/// The contended locks now, none where the platform keeps no table.
#[cfg(target_os = "linux")]
pub fn contended() -> Result<Option<Vec<Contended>>> {
    use anyhow::Context as _;
    let table = std::fs::read_to_string("/proc/locks").context("read /proc/locks")?;
    Ok(Some(parse(&table)))
}

#[cfg(not(target_os = "linux"))]
pub fn contended() -> Result<Option<Vec<Contended>>> {
    Ok(None)
}

/// The contended locks `table` lists. A blocked request follows the lock
/// it waits for, the first it conflicts with, under the same number,
/// marked `->`. An open file description's lock names no process, as `-1`,
/// and leaves it out.
pub fn parse(table: &str) -> Vec<Contended> {
    let entries: Vec<Entry> = table.lines().filter_map(entry).collect();
    (entries.chunk_by(|one, next| one.number == next.number))
        .filter_map(|lines| {
            let first = lines.first()?;
            let pids = |blocked: bool| {
                (lines.iter())
                    .filter(|line| line.blocked == blocked)
                    .filter_map(|line| line.pid)
                    .collect()
            };
            Some(Contended {
                device: first.device.clone(),
                inode: first.inode,
                holders: pids(false),
                waiters: pids(true),
            })
        })
        .filter(|lock| !lock.waiters.is_empty())
        .collect()
}

/// A line of the table.
struct Entry {
    number: String,
    blocked: bool,
    pid: Option<u32>,
    device: String,
    inode: u64,
}

/// A line's lock number, whether it is a blocked request, its process and
/// its file's device and inode.
fn entry(line: &str) -> Option<Entry> {
    let mut fields = line.split_whitespace();
    let number = fields.next()?.strip_suffix(':')?.to_owned();
    let mut fields = fields.peekable();
    let blocked = fields.next_if_eq(&"->").is_some();
    // The kind, whether it is advisory, and its mode.
    let mut fields = fields.skip(3);
    let pid = fields.next()?.parse::<i64>().ok()?;
    let (device, inode) = fields.next()?.rsplit_once(':')?;
    let pid = u32::try_from(pid).ok().filter(|pid| *pid > 0);
    Some(Entry {
        number,
        blocked,
        pid,
        device: device.to_owned(),
        inode: inode.parse().ok()?,
    })
}

#[cfg(test)]
mod tests;
