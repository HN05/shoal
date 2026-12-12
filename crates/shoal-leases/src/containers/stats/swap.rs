use serde::Deserialize;

use crate::containers::engine::Engine;

const CGROUP_ROOT: &str = "/sys/fs/cgroup";

/// `container` is an ID or a name. None off Linux, where the runtime runs its
/// containers in a VM, and where the cgroup does not say.
pub(super) async fn cgroup_swap(engine: &Engine, container: &str) -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let path = format!("/containers/{container}/json");
    let inspected: Inspected = engine.get(&path).await.ok()??;
    let pid = inspected.state.pid.filter(|pid| *pid > 0)?;
    let cgroups = tokio::fs::read_to_string(format!("/proc/{pid}/cgroup")).await;
    // The cgroup path names the container by its ID, never by its name.
    let cgroup = container_cgroup(&cgroups.ok()?, &inspected.id)?.to_owned();
    let swap = format!("{CGROUP_ROOT}{cgroup}/memory.swap.current");
    tokio::fs::read_to_string(swap)
        .await
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// The path ends at the part that names the container, as the runtime's
/// scope holds all of it. None unless a part names it, since a runtime in a
/// VM reports a PID of its own, which names another process here.
fn container_cgroup<'a>(cgroups: &'a str, id: &str) -> Option<&'a str> {
    let path = cgroups.lines().find_map(|line| line.strip_prefix("0::"))?;
    let part = path.split('/').position(|part| part.contains(id))?;
    let end: usize = (path.split('/').take(part + 1))
        .map(|part| part.len() + 1)
        .sum::<usize>()
        - 1;
    Some(&path[..end])
}

#[derive(Deserialize)]
struct Inspected {
    #[serde(rename = "Id")]
    id: String,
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
