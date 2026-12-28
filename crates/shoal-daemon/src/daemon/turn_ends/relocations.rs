//! The conversions the daemon carries on, each in a task of its own, so one
//! that waits holds back neither another nor what else waits for a turn's end.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use shoal_daemon_base::slow_record::Unit;
use shoal_ids::space_ids::SpaceId;
use tokio::task::{Id, JoinSet};

use crate::daemon::{Manager, log};

#[derive(Default)]
pub(super) struct Relocations {
    tasks: JoinSet<()>,
    running: HashMap<Id, SpaceId>,
    /// Those asked for again while they run, since what they checked may have
    /// changed.
    again: HashSet<SpaceId>,
}

impl Relocations {
    /// Carry on the conversion of each of `spaces`. One that runs already
    /// starts again once it ends.
    pub(super) fn start(&mut self, manager: &Arc<Manager>, spaces: Vec<SpaceId>) {
        let running = self.spaces();
        for space in spaces {
            match running.contains(&space) {
                true => {
                    self.again.insert(space);
                }
                false => self.spawn(manager.clone(), space),
            }
        }
    }

    fn spawn(&mut self, manager: Arc<Manager>, space: SpaceId) {
        let carried = space.clone();
        let task = self.tasks.spawn(async move {
            let unit = Unit::pass("conversion").acting_for(Some(space.clone()));
            let relocated = manager.spaces.relocate_finished_turn(&*manager, &space);
            manager.slow_record.timed(unit, &None, relocated).await;
        });
        self.running.insert(task.id(), carried);
    }

    /// The spaces whose conversions run.
    pub(super) fn spaces(&self) -> HashSet<SpaceId> {
        self.running.values().cloned().collect()
    }

    /// Wait until one ends, and return its space when it was asked for again
    /// meanwhile. Never returns while none runs.
    pub(super) async fn ended(&mut self) -> Option<SpaceId> {
        let Some(ended) = self.tasks.join_next_with_id().await else {
            return std::future::pending().await;
        };
        let task = match ended {
            Ok((task, ())) => task,
            Err(error) => {
                log!("conversion ended early: {error}");
                error.id()
            }
        };
        let space = self.running.remove(&task)?;
        self.again.take(&space)
    }
}
