use anyhow::{Context, Result, bail, ensure};

use crate::{
    items::{comment::CommentRequests, reaction::Subject, review::Reviews},
    transport::{account::Account, api::Request},
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        action::{ThreadChange, ThreadTarget},
        link::ItemKind,
        review::thread::Thread,
    },
    numbers::{CommentId, PullNumber},
};

#[shoal_forge_derive::extension(pub ThreadRequests, pub(crate) ThreadSteps)]
impl ForgeRepo {
    /// The review thread `target` names.
    pub(crate) async fn targeted_thread(
        &self,
        account: &Account,
        number: PullNumber,
        target: ThreadTarget,
    ) -> Result<Thread> {
        match target {
            ThreadTarget::Post(post) => self.post_thread(account, number, post).await,
            ThreadTarget::Comment(comment) => self.thread(account, number, comment).await,
        }
    }

    /// The review thread of the post `post` of the PR, which must be a
    /// review comment.
    pub async fn post_thread(
        &self,
        account: &Account,
        number: PullNumber,
        post: u32,
    ) -> Result<Thread> {
        let found = self.find_post(account, ItemKind::Pr, number.get(), post);
        let Subject::ReviewComment(comment) = found.await?.subject else {
            bail!(
                "{}/post{post} is not a review comment, and only review comments are in threads",
                number.selector()
            );
        };
        self.thread(account, number, comment).await
    }

    pub(crate) async fn thread(
        &self,
        account: &Account,
        number: PullNumber,
        comment: CommentId,
    ) -> Result<Thread> {
        let thread = self.kind().thread(self, account, number, comment).await?;
        thread.with_context(|| {
            format!(
                "comment {comment} is not in a review thread of {}",
                number.selector()
            )
        })
    }

    pub(crate) fn plan_thread(
        &self,
        number: PullNumber,
        thread: &Thread,
        change: &ThreadChange,
    ) -> Result<Vec<Request>> {
        let resolution = match change.resolve {
            Some(resolved) => {
                ensure!(
                    thread.resolved != Some(resolved),
                    "thread {} is already {}",
                    thread.first,
                    if resolved { "resolved" } else { "unresolved" }
                );
                Some(self.kind().resolution(self, number, thread, resolved)?)
            }
            None => None,
        };
        let reply = change
            .reply
            .as_deref()
            .map(|body| self.kind().reply(self, number, thread, body))
            .transpose()?;
        Ok(reply.into_iter().chain(resolution).collect())
    }
}

#[cfg(test)]
mod tests;
