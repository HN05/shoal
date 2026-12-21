use crate::{Spaces, daemon::Daemon, model::RestoredSpace, workers::Worker};

impl Spaces {
    pub async fn finish_forwarded_restore(
        &self,
        daemon: &dyn Daemon,
        restored: &mut RestoredSpace,
        machine: String,
    ) {
        self.prepare_saved_sessions(restored).await;
        restored.machine = Some(machine);
        confirm_listing(daemon, restored).await;
    }

    async fn prepare_saved_sessions(&self, restored: &mut RestoredSpace) {
        let trust = restored.space.worktree().is_some() && restored.removed.has_session();
        if restored.session_files.is_empty() && !trust {
            return;
        }
        let placed = self
            .run_session_worker(Worker::PlaceRestoredSessions, restored)
            .await;
        restored.session_files.clear();
        match placed {
            Ok(output) => restored.warnings.extend(
                output
                    .lines()
                    .map(|line| line.trim_start_matches("warning: ").to_owned()),
            ),
            Err(error) => restored
                .warnings
                .push(format!("cannot prepare the saved sessions: {error:#}")),
        }
    }
}

// The caller sends setup and resume through the hub as soon as it gets the
// reply.
async fn confirm_listing(daemon: &dyn Daemon, restored: &mut RestoredSpace) {
    let space = &mut restored.space;
    if !daemon.hub().listed(&space.id).await {
        restored
            .warnings
            .push(format!("the hub has not listed {} yet", space.name));
        return;
    }
    match daemon.hub().kept_number(&space.id, space.number).await {
        Ok(number) => space.number = number,
        Err(error) => restored
            .warnings
            .push(format!("cannot confirm the space number: {error:#}")),
    }
}
