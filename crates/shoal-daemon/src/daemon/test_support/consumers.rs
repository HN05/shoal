//! The store watches of the daemon's background consumers, registered as
//! their loops register them, so a test can name what a commit wakes.
use shoal_hub::daemon::Summaries;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_store::watches::{Changes, Watch};

use crate::daemon::Manager;

pub(crate) struct Consumers(Vec<(String, Watch)>);

impl Consumers {
    /// The machine-wide consumers' watches, and the terminal status watch
    /// of an agent in each of `spaces`.
    pub(crate) fn watch(manager: &Manager, spaces: &[&SpaceId]) -> Self {
        use shoal_agents::{keep_awake, program_status, queued_starts};
        let agents = &manager.agents;
        let (admission, preparations) = queued_starts::watch_inputs(agents, manager);
        let mut watches = vec![
            ("admission".to_owned(), admission),
            ("waiting preparations".to_owned(), preparations),
            (
                "open item listing".to_owned(),
                queued_starts::watch_listing(agents, manager),
            ),
            ("keep awake".to_owned(), keep_awake::watch_inputs(agents)),
            ("demo starts".to_owned(), manager.demos.watch_start_inputs()),
            (
                "hub space reports".to_owned(),
                manager.store.watch_records(manager.summary_interests()),
            ),
        ];
        for space in spaces {
            let execution = ExecutionId::from(format!("{space}-agent"));
            let status = program_status::watch_inputs(agents, space, &execution);
            watches.push((format!("terminal status of {space}"), status));
        }
        Self(watches)
    }

    /// Each consumer whose watch a commit woke since the last call, with
    /// the changes it takes, which its next pass rechecks.
    pub(crate) fn woken(&mut self) -> Vec<(String, Changes)> {
        (self.0.iter_mut())
            .filter_map(|(name, watch)| Some((name.clone(), watch.drain()?)))
            .collect()
    }
}
