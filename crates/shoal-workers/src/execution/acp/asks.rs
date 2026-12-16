//! What the wrapper asks the daemon for an ACP agent's requests: the
//! verdicts on its tool calls and the replies to its questions.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::{
    approvals::{ApprovalNumber, ApprovalRequest},
    item_numbers::ItemNumber,
    space_names::SpaceSelector,
    threads::{NewPost, OutcomeKind, Resolving, Thread, ThreadKind, ThreadNumber, ThreadOpening},
    tool_calls::{ToolCall, ToolCallVerdict},
};

use crate::client::connection::CommandPaths;
use shoal_protocol::references::WrittenIn;

/// Where the agent's requests are decided. Each approval request and
/// thread it names is one the agent's space made, which it reaches by its
/// number within that space, as a hub may renumber the space.
pub(super) trait Asks: Send + Sync {
    /// The verdict on `call`, which asking again for a pending one reads.
    fn tool_call(&self, call: ToolCall) -> BoxFuture<'_, Result<ToolCallVerdict>>;

    /// The approval request `number` as it stands now.
    fn approval(&self, number: ItemNumber) -> BoxFuture<'_, Result<ApprovalRequest>>;

    /// Withdraw the pending approval request `number`.
    fn withdraw(&self, number: ItemNumber) -> BoxFuture<'_, Result<()>>;

    /// Open a question named `name` with the coordinator.
    fn open_question(&self, name: String) -> BoxFuture<'_, Result<Thread>>;

    /// Post `post` in `thread`, which the agent's space opened; the thread
    /// as posted.
    fn post(&self, thread: &Thread, post: NewPost) -> BoxFuture<'_, Result<Thread>>;

    /// `thread` once the other side replies to the post `after`, or it is
    /// resolved.
    fn await_post(&self, thread: &Thread, after: i64) -> BoxFuture<'_, Result<Thread>>;

    /// Resolve `thread`, which the agent's space opened, as `outcome`.
    fn resolve(&self, thread: &Thread, outcome: OutcomeKind) -> BoxFuture<'_, Result<()>>;
}

/// The daemon, which the agent of `space` reaches as `paths` say.
pub(super) struct FromDaemon {
    pub(super) paths: CommandPaths,
    pub(super) space: SpaceSelector,
}

impl FromDaemon {
    /// The number that reaches `thread` where it is now: its number within
    /// the agent's space while it is numbered there, as a hub may renumber
    /// the space, and its full number in another space a new opener took
    /// it to. Each request also names the thread's key, so the daemon
    /// refuses one whose number another thread took since.
    fn reach(&self, thread: &Thread) -> ThreadNumber {
        match SpaceSelector::id(&thread.space_id) == self.space {
            true => ThreadNumber::Own(thread.number.item),
            false => ThreadNumber::Full(thread.number),
        }
    }
}

impl Asks for FromDaemon {
    fn tool_call(&self, call: ToolCall) -> BoxFuture<'_, Result<ToolCallVerdict>> {
        Box::pin(crate::client::approvals::ask_tool_call(&self.paths, call))
    }

    fn approval(&self, number: ItemNumber) -> BoxFuture<'_, Result<ApprovalRequest>> {
        Box::pin(async move {
            let own = ApprovalNumber::Own(number.item);
            let shown = crate::client::approvals::show(&self.paths, own);
            Ok(*shown.await?)
        })
    }

    fn withdraw(&self, number: ItemNumber) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            let own = ApprovalNumber::Own(number.item);
            crate::client::approvals::withdraw(&self.paths, self.space.clone(), own).await?;
            Ok(())
        })
    }

    fn open_question(&self, name: String) -> BoxFuture<'_, Result<Thread>> {
        Box::pin(async move {
            let opening = ThreadOpening::named(name);
            let kind = Some(ThreadKind::Question);
            let opened =
                crate::client::threads::open(opening, kind, None, None, WrittenIn::PlainText);
            Ok(*opened.send(&self.paths).await?)
        })
    }

    fn post(&self, thread: &Thread, post: NewPost) -> BoxFuture<'_, Result<Thread>> {
        let (number, expected) = (self.reach(thread), Some(thread.id));
        Box::pin(async move {
            let (files, code, edits) = (Vec::new(), Vec::new(), Vec::new());
            let paths = &self.paths;
            let posted = crate::client::threads::post(
                paths,
                number,
                expected,
                post,
                files,
                code,
                edits,
                None,
                WrittenIn::PlainText,
            );
            posted.await
        })
    }

    fn await_post(&self, thread: &Thread, after: i64) -> BoxFuture<'_, Result<Thread>> {
        let space = SpaceSelector::id(&thread.space_id);
        let (item, key) = (thread.number.item, Some(thread.id));
        Box::pin(async move {
            crate::client::threads::await_post(&self.paths, &space, item, after, key, false).await
        })
    }

    fn resolve(&self, thread: &Thread, outcome: OutcomeKind) -> BoxFuture<'_, Result<()>> {
        let (number, expected) = (self.reach(thread), Some(thread.id));
        let resolving = Resolving {
            outcome: Some(outcome),
            ..Resolving::default()
        };
        Box::pin(async move {
            crate::client::threads::resolve(&self.paths, number, expected, resolving, None).await?;
            Ok(())
        })
    }
}

#[cfg(test)]
pub(super) mod stand_in;
