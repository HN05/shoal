//! Following the open items of the repository the main view shows, only
//! while it shows them.
use super::{Model, Selection};
use crate::{
    effects::{DaemonEffect, Effect},
    replica::{ReplicaBatch, Source},
};

impl Model {
    /// Follow the open items of the repository the main view shows, and
    /// stop following those of one it no longer shows, whose records then
    /// show as stale until it shows them again.
    pub(super) fn follow_shown_items(&mut self) -> Vec<Effect> {
        let shown = match &self.ui.selection {
            Selection::Items(repository) => Some(repository.clone()),
            _ => None,
        };
        if shown == self.ui.followed_items {
            return Vec::new();
        }
        let mut effects = Vec::new();
        self.ui.items_lost = None;
        if let Some(repository) = self.ui.followed_items.take() {
            let source = Source::open_items(&repository);
            effects.push(Effect::Daemon(DaemonEffect::StopOpenItems { repository }));
            let state = self.replica.source_state(&source).unwrap_or_default();
            effects.extend(self.apply_batch(ReplicaBatch::of_loss(source, state)));
        }
        if let Some(repository) = shown {
            self.ui.followed_items = Some(repository.clone());
            effects.push(Effect::Daemon(DaemonEffect::FollowOpenItems { repository }));
        }
        effects
    }

    /// Whether `source` is the subscription to the open items the client
    /// follows.
    pub(super) fn follows_items_of(&self, source: &Source) -> bool {
        (self.ui.followed_items.as_ref())
            .is_some_and(|repository| *source == Source::open_items(repository))
    }
}
