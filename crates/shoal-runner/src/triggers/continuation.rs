use std::sync::Arc;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::Launch;
use shoal_protocol::triggers::{RunOutcome, TriggerRun};

use super::{
    Configured,
    firing::{Firing, failed, run},
    state::{self, Waiting},
};
use crate::{Runner, daemon::Daemon};

mod decide;

use decide::{Handover, Subject};

pub(super) struct Continued {
    space: SpaceId,
    subject: Subject,
}

impl Runner {
    /// Forgets the subjects of ended spaces.
    pub(super) async fn continued_space(
        &self,
        daemon: &dyn Daemon,
        trigger: &Configured,
        launch: &Launch,
    ) -> Result<Option<Continued>> {
        let Some(subject) = continued_subject(trigger, launch) else {
            return Ok(None);
        };
        let (scope, name) = (trigger.scope(), trigger.name.clone());
        let started = state::subjects(&self.store.state(), &scope, &name);
        if started.is_empty() {
            return Ok(None);
        }
        let live = decide::live(&daemon.spaces().present_spaces().await?);
        let continuation = decide::decide(&subject, &started, &live);
        let (scope, name, ended) = (trigger.scope(), trigger.name.clone(), continuation.ended);
        (self.store)
            .write(move |tx| {
                state::forget_subjects(tx, &scope, &name, &ended);
                Ok(())
            })
            .await?;
        Ok((continuation.space).map(|space| Continued { space, subject }))
    }

    pub(super) async fn continue_space(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        firing: &Firing,
        waiting: Waiting,
        continued: Continued,
    ) -> TriggerRun {
        let Continued { space, subject } = continued;
        let handover = decide::handover(&trigger.name, &subject, &waiting.launch);
        match hand_over(daemon, space, waiting.launch, handover).await {
            Ok(space) => TriggerRun {
                space_id: Some(space),
                ..run(firing, RunOutcome::Continued, None)
            },
            Err(error) => failed(firing, &error),
        }
    }
}

/// A review request may start the space anew.
async fn hand_over(
    daemon: &Arc<dyn Daemon>,
    space: SpaceId,
    launch: Launch,
    handover: Handover,
) -> Result<SpaceId> {
    let (space, message) = match handover {
        Handover::Message(message) => (space, Some(message)),
        Handover::Review { message } => {
            let requests = daemon.clone().review_requests();
            (requests.request_review(launch).await?, message)
        }
    };
    if let Some(message) = message {
        daemon.messages().send_message(&space, message).await?;
    }
    Ok(space)
}

pub(super) fn kept_subject(trigger: &Configured, launch: &Launch) -> Option<String> {
    continued_subject(trigger, launch).map(|subject| subject.key)
}

fn continued_subject(trigger: &Configured, launch: &Launch) -> Option<Subject> {
    (trigger.trigger.continues)
        .then(|| Subject::of(launch))
        .flatten()
}

#[cfg(test)]
mod tests;
