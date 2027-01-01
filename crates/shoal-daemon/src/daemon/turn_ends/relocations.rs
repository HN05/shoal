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
    again: HashSet<SpaceId>,
}

impl Relocations {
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

    pub(super) fn spaces(&self) -> HashSet<SpaceId> {
        self.running.values().cloned().collect()
    }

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
