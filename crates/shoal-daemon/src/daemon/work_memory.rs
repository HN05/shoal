//! The memory of Shoal's work: the limit `[machine] memory_limit` comes to
//! on this machine, as `docs/design/protection.md` describes, which caps the
//! work slice on Linux.
use std::collections::HashMap;

use shoal_core::host_readings::HostReadings;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::protocol::{ScopeMemory, SliceMemoryCap, WorkMemoryLimit};
use shoal_protocol::space_names::SpaceSelector;
use shoal_spaces::workspace_usage::MissedReading;

use super::{Manager, log};
use crate::{
    config::{Config, memory_limit::MemoryLimit},
    process::{self, load::WorkLimit},
};

impl Manager {
    /// Keep what the scope of the ended execution `id` recorded of its
    /// `memory`: a CI job's runner's raises the job's peak memory and names
    /// its kills in the job's end, which a failure to record only logs.
    pub(crate) async fn record_scope_memory(&self, id: &ExecutionId, memory: ScopeMemory) {
        if let Err(error) = self.runner.record_job_memory(id, memory).await {
            log!("runner: memory of execution {id}: {error:#}");
        }
    }

    /// The user's limit on Shoal's work, with what the latest usage sample
    /// counts of it, which protection and admission count as the machine's
    /// memory; none without a limit.
    pub(crate) fn work_limit(&self) -> Option<WorkLimit> {
        let limit = limit(&self.config(), &self.host)?;
        let now = tokio::time::Instant::now();
        let sampled = self
            .spaces
            .usage
            .with_workspaces(|usages| usages.memory(now));
        // A seed container that cannot be read leaves the work unread, as a
        // workspace's container does.
        let seed_containers = self
            .repositories
            .seeds()
            .container_memory(std::time::Instant::now());
        let sampled = (sampled.zip(seed_containers))
            .map(|(sampled, seed_containers)| sampled.with_outside(seed_containers));
        Some(WorkLimit { limit, sampled })
    }
}

/// Whether work that cannot be read holds back starts and recovery under
/// `config`: with a limit, which memory protection reads.
fn unread_work_holds(config: &Config) -> bool {
    config.machine.overload.memory.enabled && config.machine.work_memory_limit().limit.is_some()
}

/// Tells the user once, while containers the usage samples or the seed
/// builds cannot read hold back work under the limit, and again after they
/// have been read.
#[derive(Default)]
pub(crate) struct UnreadContainers {
    warned: bool,
}

impl UnreadContainers {
    /// Follow a sample that could not read the containers `missed` names,
    /// or read them all without it, and the seed build containers that
    /// cannot be read, telling the user when unread work begins to hold
    /// back starts.
    pub(crate) async fn observe(&mut self, manager: &Manager, missed: Option<Vec<MissedReading>>) {
        let seeds = (manager.repositories.seeds()).unread_containers(std::time::Instant::now());
        let unread = missed.is_some() || !seeds.is_empty();
        if !self.begins(unread && unread_work_holds(&manager.config())) {
            return;
        }
        let mut texts = Vec::new();
        if let Some(missed) = missed {
            texts.push(missed_text(manager, missed).await);
        }
        if !seeds.is_empty() {
            texts.push(seed_containers_text(manager, &seeds));
        }
        let unread = texts.join("; ");
        let message = format!(
            "Shoal's work memory cannot be read under its memory limit, so no agent starts and no stopped agent recovers until every running container project and seed build container can be read, or memory_limit = \"none\" lifts the limit: {unread}"
        );
        let kind = crate::daemon::alerts::AlertKind::LoadWarning;
        manager
            .coordination
            .notify(manager, None, kind, message)
            .await;
    }

    /// Whether unread work that now holds back starts, `holding`, began to
    /// with this sample.
    fn begins(&mut self, holding: bool) -> bool {
        let began = holding && !self.warned;
        self.warned = holding;
        began
    }
}

/// What `missed` says, naming each workspace by its number while it has one.
async fn missed_text(manager: &Manager, missed: Vec<MissedReading>) -> String {
    let read = (manager.store).read(move |db| {
        let numbers: HashMap<SpaceId, SpaceNumber> = (shoal_store::spaces::all_facts(db.state()))
            .into_iter()
            .map(|space| (space.id, space.number))
            .collect();
        let shown = |id: &SpaceId| SpaceSelector::shown(id, numbers.get(id).copied());
        let texts: Vec<String> = missed.iter().map(|reading| reading.text(shown)).collect();
        Ok(texts.join("; "))
    });
    read.await.unwrap_or_else(|error| {
        log!("spaces unread for the container readings Shoal missed: {error:#}");
        String::new()
    })
}

/// What the unread seed build containers of `repositories` are, naming each
/// repository.
fn seed_containers_text(manager: &Manager, repositories: &[RepositoryId]) -> String {
    let registered = manager.repositories.list();
    let names: Vec<&str> = (repositories.iter())
        .map(|id| match registered.iter().find(|repo| repo.id == *id) {
            Some(repo) => repo.display_name(),
            None => id.as_str(),
        })
        .collect();
    format!("the seed build container of {}", names.join(", "))
}

/// The bytes `config` limits Shoal's work to on this machine; none without
/// a limit, or for a share of RAM that cannot be read, which is logged.
pub(crate) fn limit(config: &Config, host: &HostReadings) -> Option<u64> {
    in_bytes(config.machine.work_memory_limit().limit?, host)
}

/// The limit in effect under `config`, as `shoal status` shows it, with
/// the work slice's cap where it differs.
pub(crate) fn limit_status(config: &Config, host: &HostReadings) -> WorkMemoryLimit {
    let effect = config.machine.work_memory_limit();
    let bytes = (effect.limit).and_then(|limit| in_bytes(limit, host));
    WorkMemoryLimit {
        bytes,
        percent: match effect.limit {
            Some(MemoryLimit::Percent(percent)) => Some(percent),
            _ => None,
        },
        source: effect.source,
        slice: slice_throttle().and_then(|throttle| differing(bytes, throttle, page_size())),
    }
}

/// Above what the kernel throttles the work slice, `u64::MAX` where it
/// never does; none without a slice, or for one that cannot be read, which
/// is logged.
fn slice_throttle() -> Option<u64> {
    let group = process::work_slice::control_group()?;
    (process::control_group::memory_high(&group))
        .inspect_err(|error| log!("work slice cap: {error:#}"))
        .ok()?
}

/// The slice's cap, where it throttles above `throttle`, as status shows it
/// beside the limit of `bytes`; none where the two match. The kernel keeps
/// the cap in whole pages of `page` bytes, so a limit matches the cap it
/// rounds down to.
fn differing(bytes: Option<u64>, throttle: u64, page: u64) -> Option<SliceMemoryCap> {
    let cap = (throttle != u64::MAX).then_some(throttle);
    let in_pages = bytes.map(|bytes| bytes - bytes % page.max(1));
    (cap != in_pages).then_some(SliceMemoryCap { bytes: cap })
}

/// The bytes in a page of memory.
fn page_size() -> u64 {
    rustix::param::page_size() as u64
}

/// `limit` in bytes on this machine; none for a share of RAM that cannot be
/// read, which is logged.
fn in_bytes(limit: MemoryLimit, host: &HostReadings) -> Option<u64> {
    let ram = match limit {
        MemoryLimit::Bytes(_) => 0,
        MemoryLimit::Percent(_) => (host.ram())
            .inspect_err(|error| log!("memory limit: {error:#}"))
            .ok()?,
    };
    Some(limit.bytes(ram))
}

#[cfg(target_os = "linux")]
mod cap;
#[cfg(target_os = "linux")]
pub(super) use cap::run;

#[cfg(test)]
mod tests;
