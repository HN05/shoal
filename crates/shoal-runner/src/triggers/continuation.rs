//! A continuing trigger's firing that sends its task to the agent of the
//! live space it started for the same subject, instead of starting another.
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

use decide::Subject;

/// The live space a firing continues, which the trigger started for the
/// firing's subject.
pub(super) struct Continued {
    space: SpaceId,
    subject: Subject,
}

impl Runner {
    /// The live space the continuing `trigger` started for the subject of
    /// `launch`, forgetting those of ended spaces; none for a trigger that
    /// does not continue, or a subject without such a space.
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

    /// Send the task of `waiting` to the agent of the space `continued`
    /// names: the run that continued it, or failed to.
    pub(super) async fn continue_space(
        &self,
        daemon: &dyn Daemon,
        trigger: &Configured,
        firing: &Firing,
        waiting: Waiting,
        continued: Continued,
    ) -> TriggerRun {
        let (Waiting { launch, .. }, Continued { space, subject }) = (waiting, continued);
        let message = decide::message(&trigger.name, &subject, &launch.task);
        if let Err(error) = daemon.messages().send_message(&space, message).await {
            return failed(firing, &error);
        }
        TriggerRun {
            space_id: Some(space),
            ..run(firing, RunOutcome::Continued, None)
        }
    }
}

/// The key of the subject of `launch` when `trigger` continues, for which
/// it keeps the space the launch opens.
pub(super) fn started_subject(trigger: &Configured, launch: &Launch) -> Option<String> {
    continued_subject(trigger, launch).map(|subject| subject.key)
}

/// The subject of `launch` when `trigger` continues.
fn continued_subject(trigger: &Configured, launch: &Launch) -> Option<Subject> {
    (trigger.trigger.continues)
        .then(|| Subject::of(launch))
        .flatten()
}

#[cfg(test)]
mod tests;
