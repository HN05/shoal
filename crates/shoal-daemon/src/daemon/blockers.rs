//! Clearing the blockers of queued launches and spaces, as
//! `docs/design/progress.md` describes. Each pass looks each blocking item
//! and workflow up once, however many blockers name it.
use std::collections::HashSet;

use anyhow::Result;

use crate::daemon::alerts::{About, NewAlert};
use crate::daemon::{Manager, log, progress::Cleared};
use shoal_agents::queue::wake::StillBlocked;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{progress::Progress, space_names::SpaceSelector};

use shoal_daemon_base::blockers::Target;

mod assignments;
mod display;
mod issue_edits;

impl Manager {
    /// Look up every forge blocker of the queue, of the pooled starts the
    /// hub offers this machine and of each space's progress, forget the
    /// queue's that cleared, keep the pooled starts', and clear the
    /// spaces'.
    pub(crate) async fn poll_blockers(&self) -> Result<()> {
        let mut targets: HashSet<Target> = self.agents.queued_forge_blockers().await?;
        let pooled = self.agents.pooled_forge_blockers(self).await?;
        targets.extend(pooled.targets().cloned());
        targets.extend(self.spaces.progress_forge_blockers().await?);
        let assignments = self.assignment_blockers().await;
        targets.extend(
            assignments
                .values()
                .flat_map(|issues| issues.values().flatten().cloned()),
        );
        let lookups = self.forges.look_up_blockers(targets).await;
        self.agents.keep_pooled_forge_cleared(&pooled, &lookups);
        let forgotten = self.agents.forget_cleared_launch_blockers(&lookups).await;
        self.update_assignments(assignments, &lookups).await?;
        let cleared = self.spaces.clear_progress_blockers(self, &lookups).await?;
        for space in &cleared {
            self.tell_cleared(space).await;
        }
        // A restore that waited for the space to stop being blocked may be
        // due now.
        self.agents.agent_queue().wake();
        forgotten
    }

    /// Tell the agent of the space whose blockers `cleared` names what
    /// cleared and what still blocks it; an agent stopped while blocked
    /// reads it once it runs again.
    async fn tell_cleared(&self, cleared: &Cleared) {
        let selector = SpaceSelector::id(&cleared.space);
        let progress = match self.spaces.space_progress(&selector).await {
            Ok(progress) => progress,
            Err(error) => {
                log!("blockers of {} cleared, unread: {error:#}", cleared.space);
                return;
            }
        };
        self.tell(&selector, cleared_alert(cleared, progress.as_ref()))
            .await;
    }

    /// Tell the agent of the space `id`, restored as `why` says while the
    /// space is still blocked, what blocks it.
    pub(crate) async fn tell_still_blocked(&self, id: &SpaceId, why: StillBlocked) {
        let selector = SpaceSelector::id(id);
        let progress = match self.spaces.space_progress(&selector).await {
            Ok(progress) => progress.filter(Progress::blocked),
            Err(error) => {
                log!("blockers of {id} unread for its restore: {error:#}");
                return;
            }
        };
        if let Some(progress) = progress {
            let text = still_blocked_message(&progress, why);
            self.tell(&selector, blockers_alert(text)).await;
        }
    }

    /// Queue `alert` for the agent of the space `selector` names.
    async fn tell(&self, selector: &SpaceSelector, alert: NewAlert) {
        let sent = async {
            let id = self.spaces.select_space_id(selector).await?;
            self.agents.queue_alert(self, &id, alert, false).await
        };
        if let Err(error) = sent.await {
            log!("blockers of {selector} untold: {error:#}");
        }
    }
}

/// Shoal's notice about the space's blockers, saying `text`, which waits
/// for the agent's next activity as its kind does.
fn blockers_alert(text: String) -> NewAlert {
    let kind = crate::daemon::alerts::AlertKind::BlockersChanged;
    NewAlert::shoal(kind, About::default(), text)
}

/// The notice of what `cleared` cleared, which wakes the agent: an agent
/// idle on a step's blocker has work again, though its space was never
/// blocked as a whole.
fn cleared_alert(cleared: &Cleared, progress: Option<&Progress>) -> NewAlert {
    blockers_alert(cleared_message(cleared, progress)).waking(true)
}

/// What `cleared` cleared, with what cleared each, and what of `progress`
/// still blocks the space.
fn cleared_message(cleared: &Cleared, progress: Option<&Progress>) -> String {
    let mut text = String::from("What blocked your work cleared:");
    for event in &cleared.cleared {
        let step = (event.step.as_ref()).map_or_else(String::new, |step| format!(" (step {step})"));
        let how = event.cleared.as_deref().unwrap_or("it cleared");
        text += &format!(
            "\n- {}{step}, {}: {how}",
            event.blocker.cause(),
            event.blocker.reason
        );
    }
    if let Some(progress) = progress.filter(|progress| progress.all_blockers().next().is_some()) {
        text += "\nStill open:";
        text += &open_blockers(progress);
    }
    text
}

/// What the agent of a space restored as `why` says, while `progress`
/// still blocks it, is told.
fn still_blocked_message(progress: &Progress, why: StillBlocked) -> String {
    let blockers = open_blockers(progress);
    match why {
        StillBlocked::Resumed => format!("Your work is still blocked:{blockers}"),
        StillBlocked::Alerted => format!(
            "Shoal restored you for the alerts that arrived, but your work is still \
             blocked:{blockers}\nOnce this turn ends, Shoal stops you again until \
             nothing blocks your space or another alert arrives. Remove local blockers with \
             `shoal progress --remove-blocker`. Change issue dependencies on the issue."
        ),
    }
}

/// Each blocker of `progress` on a line of its own, with its step and reason.
fn open_blockers(progress: &Progress) -> String {
    (progress.all_blockers())
        .map(|(step, blocker)| {
            let step = step.map_or_else(String::new, |step| format!(" (step {})", step.name));
            format!("\n- {}{step}, {}", blocker.cause(), blocker.reason)
        })
        .collect()
}

#[cfg(test)]
mod tests;
