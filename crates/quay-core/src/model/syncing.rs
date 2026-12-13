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
        if self.follows_items_of(&source) {
            self.ui.items_lost = None;
        }
        let mut effects = self.apply_batch(ReplicaBatch::of_update(source, update, at));
        self.keep_unsent_text();
        effects.extend(self.load_unread_panel());
        effects
    }

    pub(super) fn lose_source(&mut self, source: Source, reason: String) -> Vec<Effect> {
        // Tell the user once: when a source goes, or when it is first found
        // unreachable. Another subscription to the daemon goes with the
        // local one, which tells it.
        let state = self.replica.source_state(&source);
        if self.follows_items_of(&source) {
            self.ui.items_lost = Some(reason.clone());
        }
        if source.is_local() && state.is_none_or(|state| state.reachable) {
            self.ui.notify("Connection lost", reason, None);
        }
        self.apply_batch(ReplicaBatch::of_loss(source, state.unwrap_or_default()))
    }

    fn keep_unsent_text(&mut self) {
        let replica = &self.replica;
        let gone_spaces: Vec<_> = (self.ui.composers.iter())
            .filter(|(space, text)| !text.trim().is_empty() && replica.space(space).is_none())
            .map(|(space, _)| space.clone())
            .collect();
        let closed_threads: Vec<_> = (self.ui.answers.iter())
            .filter(|(thread, text)| {
                let asked = replica
                    .thread(**thread)
                    .is_some_and(|thread| thread.waits_for_user());
                !text.trim().is_empty() && !asked
            })
            .map(|(thread, _)| *thread)
            .collect();
        for space in gone_spaces {
            let text = self.ui.composers.remove(&space);
            self.ui
                .notify("Message not sent", "Its space is gone".to_owned(), text);
        }
        for thread in closed_threads {
            let text = self.ui.answers.remove(&thread);
            let detail = "Its thread no longer waits for an answer".to_owned();
            self.ui.notify("Answer not sent", detail, text);
        }
    }

    pub(super) fn apply_batch(&mut self, batch: ReplicaBatch) -> Vec<Effect> {
        self.replica.apply(&batch);
        self.writes.confirm(&self.replica);
        match self.config.stores_replica {
            true => vec![Effect::Shell(ShellEffect::Store(Box::new(batch)))],
            false => Vec::new(),
        }
    }

    pub(super) fn accept_write(&mut self, id: WriteId, accepted: Accepted) -> Vec<Effect> {
        let created = (self.ui.selection == Selection::Starting(id))
            .then(|| accepted.created.clone())
            .flatten();
        self.report_stopped_commands(&accepted);
        self.writes.accept(id, accepted, &self.replica);
        match created {
            Some(space) => self.select_space(space),
            None => Vec::new(),
        }
    }

    fn report_stopped_commands(&mut self, accepted: &Accepted) {
        if accepted.stopped_commands.is_empty() {
            return;
        }
        let commands: Vec<String> = (accepted.stopped_commands.iter())
            .map(|command| command.join(" "))
            .collect();
        let detail = format!(
            "The agent is back. Shoal left these stopped; run each again where you need it: {}",
            commands.join("; ")
        );
        self.ui.notify("Commands not restarted", detail, None);
    }

    pub(super) fn refuse_write(&mut self, id: WriteId, reason: String) -> Vec<Effect> {
        if let Some(pending) = self.writes.refuse(id) {
            self.roll_back(pending, reason);
        }
        Vec::new()
    }

    fn roll_back(&mut self, pending: Pending, reason: String) {
        let mut unsent = None;
        let title = match pending.write {
            Write::Answer { thread, text } => {
                let asked =
                    (self.replica.thread(thread)).is_some_and(|thread| thread.waits_for_user());
                match asked {
                    true => self.ui.restore_answer(thread, text),
                    false => unsent = Some(text),
                }
                "Answer not sent"
            }
            Write::Pick(_) => "Answer not sent",
            Write::Decide { .. } => "Decision not recorded",
            Write::Interrupt { .. } => "Turn not interrupted",
            Write::Message { space, text } => {
                match self.replica.space(&space) {
                    Some(_) => self.ui.restore_composer(space, text),
                    None => unsent = Some(text),
                }
                "Message not sent"
            }
            Write::ReadAlerts(_) => "Alerts not marked read",
            Write::Rename { .. } => "Rename refused",
            Write::Resume { .. } => "Agent not resumed",
            Write::Start(start) => {
                if self.ui.selection == Selection::Starting(pending.id) {
                    self.ui.selection = Selection::Draft(start.repository.clone());
                }
                self.ui.restore_draft(Draft {
                    repository: start.repository,
                    branch: start.branch.or(start.unsent_branch).unwrap_or_default(),
                    task: start.task,
                    mode: start.mode,
                    agent: start.agent,
                });
                "Thread not started"
            }
        };
        self.ui.notify(title, reason, unsent);
    }

    pub(super) fn load_settings(&mut self, settings: Settings) -> Vec<Effect> {
        self.settings = settings;
        Vec::new()
    }
}
