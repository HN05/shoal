use serde::Deserialize;

use crate::containers::engine::Engine;

/// Where the host mounts its cgroup v2 hierarchy.
const CGROUP_ROOT: &str = "/sys/fs/cgroup";

/// What container `id` swapped out, read from its cgroup on this host. None
/// off Linux, where the runtime runs its containers in a VM, and where the
/// cgroup does not say.
pub(super) async fn cgroup_swap(engine: &Engine, id: &str) -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let inspected: Inspected = engine.get(&format!("/containers/{id}/json")).await.ok()??;
    let pid = inspected.state.pid.filter(|pid| *pid > 0)?;
    let cgroups = tokio::fs::read_to_string(format!("/proc/{pid}/cgroup")).await;
    let cgroup = container_cgroup(&cgroups.ok()?, id)?.to_owned();
    let swap = format!("{CGROUP_ROOT}{cgroup}/memory.swap.current");
    tokio::fs::read_to_string(swap)
        .await
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// The cgroup v2 path of container `id` in `cgroups`, a process's
/// `/proc/<pid>/cgroup`: up to the part that names the container, as the
/// runtime's scope holds all of it. None unless a part names it, since a
/// runtime in a VM reports a PID of its own, which names another process
/// here.
fn container_cgroup<'a>(cgroups: &'a str, id: &str) -> Option<&'a str> {
    let path = cgroups.lines().find_map(|line| line.strip_prefix("0::"))?;
    let part = path.split('/').position(|part| part.contains(id))?;
    let end: usize = (path.split('/').take(part + 1))
        .map(|part| part.len() + 1)
        .sum::<usize>()
        - 1;
    Some(&path[..end])
}

/// The part of `GET /containers/{id}/json` that names its process.
#[derive(Deserialize)]
struct Inspected {
    #[serde(rename = "State")]
    state: State,
}

#[derive(Deserialize)]
struct State {
    #[serde(rename = "Pid", default)]
    pid: Option<u32>,
}

#[cfg(test)]
mod tests;
