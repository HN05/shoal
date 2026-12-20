use std::{collections::BTreeMap, fmt::Write as _, path::Path, process::Command, time::Duration};

use crate::support;

/// A daemon that stopped answering must not hold the report up in turn.
const QUERY_LIMIT: Duration = Duration::from_secs(20);

const DAEMON_QUERIES: [&[&str]; 5] = [
    &["status"],
    &["list", "--hidden"],
    &["queue"],
    &["log"],
    &["daemon", "slow"],
];

/// The daemon's records and its descendant processes, for a command that
/// outlasted its hang guard.
pub fn hang_report(root: &Path, daemon_pid: u32) -> String {
    let queries = DAEMON_QUERIES.map(|args| {
        let printed = daemon_query(root, args);
        format!("`shoal {}`:\n{}", args.join(" "), printed.trim_end())
    });
    let processes = descendants(daemon_pid);
    format!(
        "{}\nprocesses below the daemon:\n{processes}",
        queries.join("\n")
    )
}

fn daemon_query(root: &Path, args: &[&str]) -> String {
    match support::run::try_output_within(support::cli(root).args(args), QUERY_LIMIT) {
        Ok(output) => format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        Err(error) => error.to_string(),
    }
}

/// `ancestor` and each process below it, indented below its parent, with
/// how long it has run and its command line.
fn descendants(ancestor: u32) -> String {
    let listing = match Command::new("ps")
        .args(["-ax", "-o", "pid=,ppid=,etime=,command="])
        .output()
    {
        Ok(output) => String::from_utf8_lossy(&output.stdout).into_owned(),
        Err(error) => return format!("ps failed: {error}"),
    };
    let mut lines = BTreeMap::new();
    let mut children = BTreeMap::<u32, Vec<u32>>::new();
    for line in listing.lines() {
        let mut fields = line.split_whitespace();
        let ids = (fields.next(), fields.next());
        let (Some(Ok(pid)), Some(Ok(parent))) = (ids.0.map(str::parse), ids.1.map(str::parse))
        else {
            continue;
        };
        lines.insert(pid, line.trim());
        children.entry(parent).or_default().push(pid);
    }
    let mut tree = String::new();
    let mut pending = vec![(ancestor, 0)];
    while let Some((pid, depth)) = pending.pop() {
        if let Some(line) = lines.get(&pid) {
            let _ = writeln!(tree, "{:indent$}{line}", "", indent = depth * 2);
        }
        let below = children.get(&pid).into_iter().flatten().rev();
        pending.extend(below.map(|&child| (child, depth + 1)));
    }
    tree
}
