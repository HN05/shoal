use anyhow::{Context, Result, ensure};

use crate::{
    items::review::Reviews,
    transport::{account::Account, api::Request},
};
use shoal_forge_types::{
    ForgeRepo,
    items::{action::ThreadChange, review::thread::Thread},
    numbers::{CommentId, PullNumber},
};

#[shoal_forge_derive::extension(pub ThreadRequests, pub(crate) ThreadSteps)]
impl ForgeRepo {
    pub async fn thread(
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
