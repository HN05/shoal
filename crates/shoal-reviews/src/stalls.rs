//! Reporting a reviewer that stays idle before it submitted its review, so
//! whoever requested the review does not wait for it unaware.
use std::{sync::Arc, time::Duration};

use anyhow::Result;
use shoal_daemon_base::notifications::About;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{alerts::AlertKind, threads::ThreadSpace, time::UnixTime};
use shoal_selectors::Selector;

use crate::{
    Reviews,
    daemon::{Daemon, Stalled},
    log,
    reviews::{Review, ReviewId, ReviewState, ReviewTarget},
    store,
};

const SWEEP_INTERVAL: Duration = Duration::from_secs(60);

/// Long enough for a wake that failed to be tried again.
const IDLE_BEFORE_REPORT: Duration = Duration::from_secs(10 * 60);

pub async fn run(reviews: Arc<Reviews>, daemon: Arc<dyn Daemon>) {
    loop {
        tokio::time::sleep(SWEEP_INTERVAL).await;
        let _operation = reviews.gates.operation().await;
        reviews
            .report_stalled_reviews(&*daemon, UnixTime::now())
            .await;
    }
}

impl Reviews {
    /// Report each pending review whose reviewer stalled, once per turn it
    /// stalls after.
    pub async fn report_stalled_reviews(&self, daemon: &dyn Daemon, now: UnixTime) {
        let before = now - IDLE_BEFORE_REPORT;
        for (id, reviewer) in store::reviewing_since(&self.store.state(), before) {
            if let Err(error) = self.report_if_stalled(daemon, id, &reviewer, before).await {
                log!("stalled reviewer of review {id}: {error:#}");
            }
        }
    }

    /// Records the report only once it was sent, so a crash in between
    /// repeats it.
    async fn report_if_stalled(
        &self,
        daemon: &dyn Daemon,
        id: ReviewId,
        reviewer: &SpaceId,
        before: UnixTime,
    ) -> Result<()> {
        let Some(stalled) = daemon.agents().stalled(reviewer, before).await? else {
            return Ok(());
        };
        if store::stalled_turn(&self.store.state(), id) == Some(stalled.turn) {
            return Ok(());
        }
        let review = self.stored(id).await?;
        if review.state != ReviewState::Pending {
            return Ok(());
        }
        let Some(space) = review.reviewer() else {
            return Ok(());
        };
        let untold = store::untold(&self.store.state(), id);
        let message = message(&review, space, stalled, untold);
        self.tell_requester(daemon, &review, message).await?;
        (self.store)
            .write(move |tx| {
                store::set_stalled_turn(tx, id, stalled.turn);
                Ok(())
            })
            .await
    }

    async fn tell_requester(
        &self,
        daemon: &dyn Daemon,
        review: &Review,
        message: String,
    ) -> Result<()> {
        let kind = AlertKind::ReviewStalled;
        if review.held_by_user() {
            let about = About::space(&review.workspace, &review.workspace_id);
            daemon.notices().notify(about, kind, message).await;
            return Ok(());
        }
        daemon
            .messages()
            .message(&review.workspace_id, kind, message)
            .await
    }
}

/// The command to run is the one that has the reviewer continue, since
/// cancelling the review drops the findings it opened. A reviewer that the
/// request never reached starts only once asked again.
fn message(review: &Review, reviewer: &ThreadSpace, stalled: Stalled, untold: bool) -> String {
    let (id, named) = (review.selector(), reviewer.label());
    let space = (reviewer.number).map_or_else(
        || reviewer.id.to_string(),
        |number| Selector::from(number).to_string(),
    );
    let state = match stalled.asleep {
        true => "asleep",
        false => "idle",
    };
    let next = match (untold, stalled.asleep) {
        (true, _) => format!("{} to ask it again", request_command(&review.target)),
        (false, true) => format!("shoal resume {space} to have it continue"),
        (false, false) => format!("shoal restart {space} to have it continue"),
    };
    format!(
        "{id} is unfinished, but its reviewer {named} is {state} with nothing left to wait for. \
         Run {next}."
    )
}

fn request_command(target: &ReviewTarget) -> String {
    match target {
        ReviewTarget::Workspace => "shoal review request".to_owned(),
        ReviewTarget::Pr { url, .. } => format!("shoal review request --pr {url}"),
    }
}

#[cfg(test)]
mod tests;
