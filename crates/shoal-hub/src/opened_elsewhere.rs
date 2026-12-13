use std::{collections::HashMap, sync::Mutex, time::Duration};

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{Member, directory::Directory};
use tokio::time::Instant;

use crate::{Hub, daemon::Daemon, log};

/// A cleanup
/// pass or a status asks for every space, or twice for one, and so reads
/// the hub's directory once. The reports the directory lists lag behind
/// their machines about as long.
const FRESH: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Waiting(Mutex<Option<(Instant, HashMap<SpaceId, usize>)>>);

impl Waiting {
    fn of(&self, id: &SpaceId) -> Option<usize> {
        let last = self.0.lock().unwrap();
        let (_, counts) = last.as_ref().filter(|(read, _)| read.elapsed() < FRESH)?;
        Some(counts.get(id).copied().unwrap_or_default())
    }
}

impl Hub {
    pub async fn waiting_elsewhere(&self, daemon: &dyn Daemon, id: &SpaceId) -> usize {
        if let Some(count) = self.waiting.of(id) {
            return count;
        }
        let counts = self.read_waiting(daemon).await;
        let count = counts.get(id).copied().unwrap_or_default();
        *self.waiting.0.lock().unwrap() = Some((Instant::now(), counts));
        count
    }

    async fn read_waiting(&self, daemon: &dyn Daemon) -> HashMap<SpaceId, usize> {
        match self.directory_or_known(daemon).await {
            Ok(Some((machine, directory))) => waiting_by_opener(&machine, &directory),
            Ok(None) => HashMap::new(),
            Err(error) => {
                log!("hub: could not read the threads spaces opened elsewhere: {error:#}");
                HashMap::new()
            }
        }
    }

    pub async fn other_machines(&self, daemon: &dyn Daemon) -> Vec<Member> {
        match self.directory_or_known(daemon).await {
            Ok(Some((machine, directory))) => (directory.machines.into_iter())
                .filter(|member| member.id != machine)
                .collect(),
            Ok(None) => Vec::new(),
            Err(error) => {
                log!("hub: could not read the other machines: {error:#}");
                Vec::new()
            }
        }
    }
}

fn waiting_by_opener(
    machine: &shoal_ids::member_ids::MemberId,
    directory: &Directory,
) -> HashMap<SpaceId, usize> {
    let mut counts = HashMap::new();
    let threads = (directory.spaces.iter())
        .filter(|listed| &listed.machine != machine)
        .flat_map(|listed| &listed.space.threads);
    for thread in threads.filter(|thread| thread.is_waiting()) {
        if let Some(opener) = thread.opener_id() {
            *counts.entry(opener.clone()).or_default() += 1;
        }
    }
    counts
}
