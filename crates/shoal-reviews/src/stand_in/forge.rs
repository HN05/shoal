//! The forge, which records the reviews posted on it, and fails the posts
//! a test asks it to fail.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_forge::items::action::{Sent, Unanswered};
use shoal_ids::space_ids::SpaceId;

use super::Recorded;
use crate::daemon::Forge;
use crate::forge::items::{reference::ItemRef, review::NewReview};

/// How the stand-in forge fails a post.
#[derive(Debug, Clone, Copy)]
pub(crate) enum PostFailure {
    /// The forge refuses it.
    Refused,
    /// The forge takes it, and what follows fails.
    AfterSending,
    /// The forge takes it, and its answer is lost.
    Unanswered,
}

impl Forge for Recorded {
    fn post<'a>(
        &'a self,
        _space: &'a SpaceId,
        pull: &'a ItemRef,
        review: NewReview,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if let Some(seen) = self.on_post.lock().unwrap().as_ref() {
                seen();
            }
            let failure = self.post_failures.lock().unwrap().pop_front();
            if let Some(PostFailure::Refused) = failure {
                anyhow::bail!("the forge refused the review");
            }
            self.posted.lock().unwrap().push((pull.clone(), review));
            match failure {
                Some(PostFailure::AfterSending) => {
                    let failed = anyhow::anyhow!("reading the PR failed");
                    Err(failed.context(Sent {
                        authored: Vec::new(),
                    }))
                }
                Some(PostFailure::Unanswered) => {
                    Err(anyhow::anyhow!("no response within 30 seconds").context(Unanswered))
                }
                _ => Ok(()),
            }
        })
    }
}
