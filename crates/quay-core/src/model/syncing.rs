//! Keeping the model in step with its sources: their records, their loss,
//! and the daemon's answers to writes.
use shoal_protocol::{subscriptions::Update, time::UnixTime};

use super::{Draft, Model, Selection};
use crate::{
    effects::{Effect, ShellEffect},
    replica::{ReplicaBatch, Source},
    settings::Settings,
    writes::{Accepted, Pending, Write, WriteId},
};

impl Model {
    pub(super) fn apply_records(
        &mut self,
        source: Source,
        update: Update,
        at: UnixTime,
    ) -> Vec<Effect> {
        self.now = self.now.max(at);
        self.apply_batch(ReplicaBatch::of_update(source, update, at))
    }

    pub(super) fn lose_source(&mut self, source: Source, reason: String) -> Vec<Effect> {
        // Tell the user once: when a source goes, or when it is first found
        // unreachable.
        let state = self.replica.source_state(&source);
        if state.is_none_or(|state| state.reachable) {
            self.ui.notify("Connection lost", reason);
        }
        self.apply_batch(ReplicaBatch::of_loss(source, state.unwrap_or_default()))
    }

    /// Apply `batch`, confirm the writes it shows, and store it when the
    /// client keeps its own replica.
    fn apply_batch(&mut self, batch: ReplicaBatch) -> Vec<Effect> {
        self.replica.apply(&batch);
        self.writes.confirm(&self.replica);
        match self.config.stores_replica {
            true => vec![Effect::Shell(ShellEffect::Store(Box::new(batch)))],
            false => Vec::new(),
        }
    }

    pub(super) fn accept_write(&mut self, id: WriteId, accepted: Accepted) -> Vec<Effect> {
        if self.ui.selection == Selection::Starting(id)
            && let Some(created) = &accepted.created
        {
            self.ui.selection = Selection::Space(created.clone());
        }
        self.writes.accept(id, accepted, &self.replica);
        Vec::new()
    }

    pub(super) fn refuse_write(&mut self, id: WriteId, reason: String) -> Vec<Effect> {
        if let Some(pending) = self.writes.refuse(id) {
            self.roll_back(pending, reason);
        }
        Vec::new()
    }

    /// Undo what `pending` showed, giving back what the user typed, and
    /// tell the user why the daemon refused it.
    fn roll_back(&mut self, pending: Pending, reason: String) {
        let title = match pending.write {
            Write::Answer { thread, text } => {
                self.ui.restore_answer(thread, text);
                "Answer not sent"
            }
            Write::Decide { .. } => "Decision not recorded",
            Write::Message { space, text } => {
                self.ui.restore_composer(space, text);
                "Message not sent"
            }
            Write::Rename { .. } => "Rename refused",
            Write::Start(start) => {
                if self.ui.selection == Selection::Starting(pending.id) {
                    self.ui.selection = Selection::Draft(Draft {
                        repository: start.repository,
                        environment: start.environment,
                        branch: start.branch.unwrap_or_default(),
                        task: start.task,
                    });
                }
                "Thread not started"
            }
        };
        self.ui.notify(title, reason);
    }

    pub(super) fn load_settings(&mut self, settings: Settings) -> Vec<Effect> {
        self.settings = settings;
        Vec::new()
    }
}
