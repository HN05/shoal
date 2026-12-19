//! The review requests a test makes, which the new reviewer the test names
//! takes, else the reviewer that the latest launch of the same PR opened.
use std::sync::Arc;

use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::Launch;

use super::Recorded;
use crate::daemon::ReviewRequests;

impl ReviewRequests for Recorded {
    fn request_review(self: Arc<Self>, launch: Launch) -> BoxFuture<'static, Result<SpaceId>> {
        Box::pin(async move {
            let new = self.new_reviewer.lock().unwrap().clone();
            let launched = self.launched.lock().unwrap();
            let opened = (launched.iter().rev())
                .find(|(_, started)| started.target == launch.target)
                .map(|(space, _)| space.clone());
            drop(launched);
            let reviewer = (new.or(opened)).context("no launch opened a reviewer of the PR")?;
            let request = (reviewer.clone(), launch);
            self.review_requests.lock().unwrap().push(request);
            Ok(reviewer)
        })
    }
}
