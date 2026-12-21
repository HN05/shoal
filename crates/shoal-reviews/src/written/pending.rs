//! The machine that runs a workspace keeps the reviews of it, so a request
//! reads every machine that runs a space its caller sees. A request another
//! machine forwarded here reads this machine's alone, so it is never
//! forwarded again.
use anyhow::{Context as _, Result, bail, ensure};
use futures_util::future::join_all;
use serde::de::DeserializeOwned;
use shoal_daemon_base::{callers::Caller, log};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::Member,
    protocol::{Body, Operation, ReviewMethod},
    reach::Question,
    reviews::Review,
    space_names::SpaceSelector,
};

use super::Writer;
use crate::{Reviews, daemon::Daemon, model::Space};

pub struct Pending<'a> {
    reviews: &'a Reviews,
    daemon: &'a dyn Daemon,
    caller: &'a Caller,
    forwarded: bool,
}

struct Kept {
    review: Review,
    machine: Option<Member>,
}

impl<'a> Pending<'a> {
    pub fn new(
        reviews: &'a Reviews,
        daemon: &'a dyn Daemon,
        caller: &'a Caller,
        forwarded: bool,
    ) -> Self {
        Self {
            reviews,
            daemon,
            caller,
            forwarded,
        }
    }

    pub async fn reviews(&self) -> Result<Vec<Review>> {
        let kept = self.kept().await?;
        Ok(kept.into_iter().map(|kept| kept.review).collect())
    }

    pub async fn submit_only(&self, approve: bool, summary: Option<String>) -> Result<Review> {
        let kept = self.kept().await?;
        ensure!(
            !kept.is_empty(),
            "you have no pending review; open its first comment with shoal thread open --space \
             <space> --severity"
        );
        let only = only(kept)
            .context("you have several pending reviews; name the space whose review to submit")?;
        let workspace = SpaceSelector::id(&only.review.workspace_id);
        match only.machine {
            None => {
                let submitted =
                    (self.reviews).submit(self.daemon, &workspace, self.writer(), approve, summary);
                submitted.await
            }
            Some(machine) => {
                let method = ReviewMethod::SubmitReview {
                    workspace: Some(workspace),
                    approve,
                    summary,
                };
                self.ask(&machine, method).await
            }
        }
    }

    /// `here` says `space` is the one the command runs in, where with
    /// nothing to cancel the caller's only pending review goes.
    pub async fn cancel_unnumbered(
        &self,
        space: Option<&SpaceSelector>,
        here: bool,
    ) -> Result<Review> {
        let chat = match space {
            Some(space) => self.reviews.chat(self.daemon, space).await?,
            None => None,
        };
        match (chat, space, here) {
            (Some(chat), _, _) => self.cancel_in_chat(&chat, here).await,
            (None, Some(space), true) => self.cancel_here(space).await,
            (None, space, _) => {
                (self.reviews)
                    .cancel(self.daemon, space, None, self.by())
                    .await
            }
        }
    }

    async fn cancel_in_chat(&self, chat: &Space, here: bool) -> Result<Review> {
        let controlled =
            (self.reviews).of_linked_prs(self.daemon, self.caller, chat, Question::Control);
        let active = (controlled.await?.into_iter()).find(|review| review.state.is_active());
        match active {
            Some(active) => {
                (self.reviews)
                    .cancel(self.daemon, None, Some(active.id), self.by())
                    .await
            }
            None if here => self.cancel_only().await,
            None => bail!(
                "no review of {}'s PRs in a workspace you control is queued or running",
                chat.name
            ),
        }
    }

    async fn cancel_here(&self, here: &SpaceSelector) -> Result<Review> {
        let reviews = self.reviews;
        let writer = self.writer();
        let here_pending = match reviews.pending_of(self.daemon, here, &writer).await? {
            Some(id) => Some(id),
            None => reviews.pending_of_reviewers(self.daemon, here).await?,
        };
        match here_pending {
            Some(id) => reviews.cancel(self.daemon, None, Some(id), self.by()).await,
            None => self.cancel_only().await,
        }
    }

    /// Cancels the caller's only pending review, on whichever machine keeps it.
    async fn cancel_only(&self) -> Result<Review> {
        let reviews = self.reviews;
        let only = only(self.kept().await?)
            .context("nothing here to cancel, nor is any one review of yours pending")?;
        match only.machine {
            None => {
                let cancelled = reviews.cancel(self.daemon, None, Some(only.review.id), self.by());
                cancelled.await
            }
            Some(machine) => {
                let method = ReviewMethod::CancelReview {
                    workspace: Some(SpaceSelector::id(&only.review.workspace_id)),
                    number: None,
                    here: false,
                };
                self.ask(&machine, method).await
            }
        }
    }

    async fn kept(&self) -> Result<Vec<Kept>> {
        let here = (self.reviews).pending_reviews(self.daemon, self.writer());
        let mut kept: Vec<Kept> = (here.await?.into_iter())
            .map(|review| Kept {
                review,
                machine: None,
            })
            .collect();
        if !self.forwarded {
            let machines = self.machines().await;
            let elsewhere = join_all(machines.into_iter().map(|machine| self.kept_on(machine)));
            kept.extend(elsewhere.await.into_iter().flatten());
        }
        kept.sort_by_key(|kept| kept.review.created_at);
        Ok(kept)
    }

    async fn machines(&self) -> Vec<Member> {
        let machines = self.daemon.machines().machines_seen(self.caller);
        machines.await.unwrap_or_else(|error| {
            log!("could not ask the hub which machines keep pending reviews: {error:#}");
            Vec::new()
        })
    }

    async fn kept_on(&self, machine: Member) -> Vec<Kept> {
        match self
            .ask::<Vec<Review>>(&machine, ReviewMethod::PendingReviews)
            .await
        {
            Ok(reviews) => (reviews.into_iter())
                .map(|review| Kept {
                    review,
                    machine: Some(machine.clone()),
                })
                .collect(),
            Err(error) => {
                log!(
                    "{} kept no pending review read here: {error:#}",
                    machine.name
                );
                Vec::new()
            }
        }
    }

    async fn ask<T: DeserializeOwned>(&self, machine: &Member, method: ReviewMethod) -> Result<T> {
        let operation = Operation::Review(method);
        let asked = self
            .daemon
            .machines()
            .ask_machine(machine, operation, self.caller);
        let Body::ReviewPieces(pieces) = asked.await? else {
            bail!(
                "machine {} answered a review request unexpectedly",
                machine.name
            );
        };
        let json: String = pieces.into_iter().map(|piece| piece.0).collect();
        (serde_json::from_str(&json))
            .with_context(|| format!("machine {} sent an invalid review", machine.name))
    }

    fn writer(&self) -> Writer {
        Writer::of_party(&self.caller.space_id)
    }

    fn by(&self) -> Option<SpaceId> {
        self.caller.space_id.clone().unless_root()
    }
}

fn only(mut kept: Vec<Kept>) -> Option<Kept> {
    match kept.len() {
        1 => kept.pop(),
        _ => None,
    }
}
