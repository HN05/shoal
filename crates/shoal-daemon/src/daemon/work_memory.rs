use std::collections::HashMap;

use shoal_core::host_readings::HostReadings;
use shoal_daemon_base::alerts::{About, AlertKind, NewAlert};
use shoal_daemon_base::conditions::{self, Condition, Ongoing};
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
    pub(crate) async fn record_scope_memory(&self, id: &ExecutionId, memory: ScopeMemory) {
        if let Err(error) = self.runner.record_job_memory(id, memory).await {
            log!("runner: memory of execution {id}: {error:#}");
        }
    }

    pub(crate) fn work_limit(&self) -> Option<WorkLimit> {
        let limit = limit(&self.config(), &self.host)?;
        let now = tokio::time::Instant::now();
        let sampled = self
            .spaces
            .usage
            .with_workspaces(|usages| usages.memory(now));
        let seed_containers = self
            .repositories
            .seeds()
            .container_memory(std::time::Instant::now());
        let sampled = (sampled.zip(seed_containers))
            .map(|(sampled, seed_containers)| sampled.with_outside(seed_containers));
        Some(WorkLimit { limit, sampled })
    }
}

fn unread_work_holds(config: &Config) -> bool {
    config.machine.overload.memory.enabled && config.machine.work_memory_limit().limit.is_some()
}

pub(crate) async fn follow_unread(manager: &Manager, missed: Option<Vec<MissedReading>>) {
    let seeds = (manager.repositories.seeds()).unread_containers(std::time::Instant::now());
    let unread = missed.is_some() || !seeds.is_empty();
    if !unread || !unread_work_holds(&manager.config()) {
        let ended = conditions::end(&manager.store, Condition::UnreadWorkMemory, |_| false);
        if let Err(error) = ended.await {
            log!("the end of unread work memory not recorded: {error:#}");
        }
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
        "Shoal's work memory cannot be read under its memory limit, so no agent starts and no stopped agent recovers until every running container project and seed build container can be read: {unread}"
    );
    let news = NewAlert::shoal(AlertKind::LoadWarning, About::default(), message)
        .for_owner("Setting memory_limit = \"none\" lifts the limit")
        .while_ongoing(Ongoing::new(Condition::UnreadWorkMemory, ""));
    if let Err(error) = manager.coordination.tell_machine(manager, news).await {
        log!("unread work memory not reported: {error:#}");
    }
}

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

pub(crate) fn limit(config: &Config, host: &HostReadings) -> Option<u64> {
    in_bytes(config.machine.work_memory_limit().limit?, host)
}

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

fn slice_throttle() -> Option<u64> {
    let group = process::work_slice::control_group()?;
    (process::control_group::memory_high(&group))
        .inspect_err(|error| log!("work slice cap: {error:#}"))
        .ok()?
}

/// The kernel keeps the cap in whole pages of `page` bytes, so a limit matches
/// the cap it rounds down to.
fn differing(bytes: Option<u64>, throttle: u64, page: u64) -> Option<SliceMemoryCap> {
    let cap = (throttle != u64::MAX).then_some(throttle);
    let in_pages = bytes.map(|bytes| bytes - bytes % page.max(1));
    (cap != in_pages).then_some(SliceMemoryCap { bytes: cap })
}

fn page_size() -> u64 {
    rustix::param::page_size() as u64
}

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
