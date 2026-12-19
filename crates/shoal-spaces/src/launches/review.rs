//! Starts in the `review` mode, which a review request carries out: the
//! request makes a new reviewer's workspace, and the start begins its agent
//! there. A trigger's later firing of such a start requests a review of the
//! reviewer it has. See `docs/design/reviews.md`.
use std::sync::Arc;

use anyhow::{Context as _, Result, bail, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::{ItemChoice, Launch, LaunchSource, StartTarget};
use shoal_protocol::protocol::ItemContext;
use shoal_protocol::reviews::{InfluenceKind, RequestTarget, ReviewId, ReviewRequest};
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::{Daemon, ReviewerToStart};
use crate::scope::Caller;
use crate::{Spaces, log};

impl Spaces {
    /// The launch that carries out `launch`, a start of a new reviewer, as
    /// a review request for one: of its agent in the workspace the request
    /// made, which the daemon starts since the request checked the caller,
    /// with the review it asked for. A trigger's review publishes itself.
    pub(super) async fn reviewer_launch(
        &self,
        daemon: &dyn Daemon,
        launch: Launch,
        source: &LaunchSource,
        caller: &Caller,
    ) -> Result<(Launch, ReviewId)> {
        ensure!(
            launch.machine.is_none(),
            "a reviewer starts on the machine that keeps what it reviews; leave out --machine"
        );
        // The launch that follows runs as the root, so the caller's own
        // limits decide the permissions it gives first.
        let repository = self.found_repository(daemon, &launch, caller).await?;
        (daemon.coordination().ensure_caller_holds(
            daemon.coordination_daemon(),
            caller,
            &launch.permissions,
            repository.as_ref().map(|repository| &repository.id),
        ))
        .await?;
        let publish = matches!(source, LaunchSource::Trigger { .. });
        let request = ReviewRequest {
            fresh: true,
            ..self
                .review_request(daemon, &launch, publish, caller)
                .await?
        };
        let requested = daemon.reviews().request_review(request, caller).await?;
        let review = requested.review;
        let start = (requested.start).context("a request for a new reviewer made none")?;
        if launch.prompt.is_some()
            && let Err(error) = daemon
                .reviews()
                .record_influence_on(caller, &start.space, InfluenceKind::Task)
                .await
        {
            self.drop_reviewer_request(daemon, review).await;
            return Err(error);
        }
        Ok((reviewer_start(launch, start), review))
    }

    /// Request a review of what `launch`, a trigger's start of a new
    /// reviewer, names, as `shoal review request` does, and start the
    /// reviewer's agent where none runs, with what `launch` gives it but its
    /// task, which the trigger sends on its own. The request comes from the
    /// user, as a trigger acts. The review publishes itself, as a trigger's
    /// does. The reviewer's space.
    pub async fn request_trigger_review(
        &self,
        daemon: &Arc<dyn Daemon>,
        launch: Launch,
    ) -> Result<SpaceId> {
        let caller = Caller::root();
        let request = self.review_request(&**daemon, &launch, true, caller);
        let requested = daemon
            .reviews()
            .request_review(request.await?, caller)
            .await?;
        let Some(start) = requested.start else {
            return Ok(requested.reviewer);
        };
        let reviewer = continued_reviewer_start(launch, start);
        let launched = self.launch_given(daemon, reviewer, LaunchSource::Manual, Caller::root());
        if let Err(error) = launched.await {
            // No agent writes the review the request asked for.
            self.drop_reviewer_request(&**daemon, requested.review)
                .await;
            return Err(error);
        }
        Ok(requested.reviewer)
    }

    /// The review request `shoal review request` makes of what `launch`, a
    /// start in the `review` mode, names: of the reviewer it already has,
    /// at its current head, else of a new one. With `publish`, the review
    /// publishes itself to its PR once finished.
    async fn review_request(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        publish: bool,
        caller: &Caller,
    ) -> Result<ReviewRequest> {
        Ok(ReviewRequest {
            target: self.review_target(daemon, launch, caller).await?,
            agent: launch.agent.clone(),
            model: launch.model.clone(),
            fresh: false,
            publish,
        })
    }

    /// Cancel `review`, whose reviewer's launch failed.
    pub(super) async fn drop_reviewer_request(&self, daemon: &dyn Daemon, review: ReviewId) {
        if let Err(error) = daemon.reviews().drop_reviewer_request(review).await {
            log!("cancelling review {review}, whose reviewer did not start: {error:#}");
        }
    }

    /// What `launch` asks to review: the PR it names, by `--pr` or a link,
    /// in the context of the space `--parent` names, else the one it is
    /// made in, else its repository's checkout; else that space's work.
    async fn review_target(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        caller: &Caller,
    ) -> Result<RequestTarget> {
        let named = launch.pr.as_ref().and_then(ItemChoice::named).cloned();
        let pull = named.or_else(|| match &launch.target {
            Some(StartTarget::Pull(url)) => Some(url.clone().into()),
            _ => None,
        });
        let own = caller.space_id.clone().unless_root();
        let space = (launch.parent.clone()).or_else(|| own.as_ref().map(SpaceSelector::id));
        Ok(match (pull, space) {
            (Some(item), Some(space)) => RequestTarget::Pr {
                context: ItemContext::space(space),
                item,
            },
            (Some(item), None) => {
                let found = self.found_repository(daemon, launch, caller).await?;
                let repository = found.context("name the PR's repository with --repo")?;
                RequestTarget::Pr {
                    context: ItemContext::Checkout(repository.id),
                    item,
                }
            }
            (None, Some(space)) => RequestTarget::Space { space },
            (None, None) => {
                bail!("name what to review: a PR, or with --parent the space whose work it is")
            }
        })
    }
}

/// The start of the agent of the new reviewer `start` names, with what
/// `launch`, the start it carries out, gives that agent: its task,
/// permissions, blockers, priority and terminal.
fn reviewer_start(launch: Launch, start: ReviewerToStart) -> Launch {
    let (prompt, args) = match launch.prompt {
        Some(prompt) => (Some(format!("{}\n\n{prompt}", start.task)), launch.task),
        None => (
            None,
            std::iter::once(start.task).chain(launch.task).collect(),
        ),
    };
    Launch {
        prompt,
        permissions: launch.permissions,
        blockers: launch.blockers,
        priority: launch.priority,
        now: launch.now,
        here: launch.here,
        directory: launch.directory,
        env: launch.env,
        ..Launch::of_reviewer(&start.space, start.agent, start.model, args)
    }
}

/// The start of the agent of the reviewer `start` names, which a trigger's
/// later firing of `launch` asks for: what `launch` gives that agent but its
/// task and prompt.
fn continued_reviewer_start(launch: Launch, start: ReviewerToStart) -> Launch {
    let given = Launch {
        prompt: None,
        task: Vec::new(),
        ..launch
    };
    reviewer_start(given, start)
}

#[cfg(test)]
mod tests;
