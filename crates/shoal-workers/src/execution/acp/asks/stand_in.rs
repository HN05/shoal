//! A daemon the tests script, which records what the wrapper asks of it.
use std::{
    collections::VecDeque,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::{
    approvals::ApprovalRequest,
    item_numbers::ItemNumber,
    protocol::{ErrorCode, RemoteError},
    threads::{Holder, NewPost, OutcomeKind, Post, Sender, Side, Thread, ThreadKind},
    tool_calls::{ToolCall, ToolCallVerdict},
};
use tokio::sync::mpsc;

use super::Asks;

/// What the wrapper asked.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::execution::acp) enum Asked {
    ToolCall(String),
    Approval(ItemNumber),
    Withdraw(ItemNumber),
    Open(String),
    Post(Box<NewPost>),
    AwaitPost(i64),
    Resolve(OutcomeKind),
}

/// Hands out the scripted answers in order, and waits forever for an
/// answer it has none left of.
pub(in crate::execution::acp) struct Scripted {
    /// Each verdict, the daemon's time to give it, or its refusal.
    verdicts: Mutex<VecDeque<(Duration, Result<ToolCallVerdict, RemoteError>)>>,
    pub(in crate::execution::acp) approvals: Mutex<VecDeque<ApprovalRequest>>,
    /// Each reply to the question, as the posts that follow its own.
    pub(in crate::execution::acp) replies: Mutex<VecDeque<Vec<Post>>>,
    /// The daemon's time to open the question.
    opening: Duration,
    /// Whether the daemon refuses the question's post.
    refuses_post: bool,
    /// Posts that come before the next post the wrapper makes in the
    /// question it asked.
    racing: Mutex<Vec<Post>>,
    asked: mpsc::UnboundedSender<Asked>,
}

impl Scripted {
    pub(in crate::execution::acp) fn new() -> (Self, mpsc::UnboundedReceiver<Asked>) {
        let (asked, received) = mpsc::unbounded_channel();
        let scripted = Self {
            verdicts: Mutex::default(),
            approvals: Mutex::default(),
            replies: Mutex::default(),
            opening: Duration::ZERO,
            refuses_post: false,
            racing: Mutex::default(),
            asked,
        };
        (scripted, received)
    }

    /// Script `verdicts` for the tool calls asked about.
    pub(in crate::execution::acp) fn with_verdicts(
        self,
        verdicts: impl IntoIterator<Item = ToolCallVerdict>,
    ) -> Self {
        let given = verdicts
            .into_iter()
            .map(|verdict| (Duration::ZERO, Ok(verdict)));
        lock(&self.verdicts).extend(given);
        self
    }

    /// Script `verdict` for the next tool call, given `after` it is asked.
    pub(in crate::execution::acp) fn with_late_verdict(
        self,
        after: Duration,
        verdict: ToolCallVerdict,
    ) -> Self {
        lock(&self.verdicts).push_back((after, Ok(verdict)));
        self
    }

    /// Script the daemon's refusal of the next tool call.
    pub(in crate::execution::acp) fn with_refusal(self) -> Self {
        let refusal = RemoteError {
            code: ErrorCode::OperationFailed,
            message: "refused".into(),
        };
        lock(&self.verdicts).push_back((Duration::ZERO, Err(refusal)));
        self
    }

    /// Have `posts` come before the next post the wrapper makes in the
    /// question it asked.
    pub(in crate::execution::acp) fn with_racing(self, posts: Vec<Post>) -> Self {
        *lock(&self.racing) = posts;
        self
    }

    /// Refuse the question's post.
    pub(in crate::execution::acp) fn with_refused_post(self) -> Self {
        Self {
            refuses_post: true,
            ..self
        }
    }

    /// Open the question `after` it is asked.
    pub(in crate::execution::acp) fn with_late_question(self, after: Duration) -> Self {
        Self {
            opening: after,
            ..self
        }
    }

    pub(in crate::execution::acp) fn with_approvals(
        self,
        approvals: impl IntoIterator<Item = ApprovalRequest>,
    ) -> Self {
        lock(&self.approvals).extend(approvals);
        self
    }

    pub(in crate::execution::acp) fn with_replies(
        self,
        replies: impl IntoIterator<Item = Vec<Post>>,
    ) -> Self {
        lock(&self.replies).extend(replies);
        self
    }

    fn record(&self, asked: Asked) {
        let _ = self.asked.send(asked);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The next of `script`, or a wait that never ends.
fn next<T: Send + 'static>(script: &Mutex<VecDeque<T>>) -> BoxFuture<'static, Result<T>> {
    let next = lock(script).pop_front();
    Box::pin(async move {
        match next {
            Some(next) => Ok(next),
            None => std::future::pending().await,
        }
    })
}

/// The question thread the wrapper opened, with `posts` and resolved or
/// not.
pub(in crate::execution::acp) fn thread(posts: Vec<Post>, resolved: bool) -> Thread {
    use shoal_protocol::threads::{Outcome, Resolution};
    Thread {
        id: 1,
        number: ItemNumber {
            space: 4.into(),
            item: 2,
        },
        space_id: "space".into(),
        space: "space".into(),
        kind: ThreadKind::Question,
        finding: None,
        name: "Proceed?".into(),
        opener: Sender::Space,
        opener_space: None,
        numbers: Vec::new(),
        holder: Holder::User,
        created_at: shoal_protocol::time::UnixTime::from_seconds(1),
        posts,
        resolution: resolved.then(|| Resolution {
            outcome: Outcome::Answered,
            by: Sender::User,
            by_space: None,
            resolved_at: shoal_protocol::time::UnixTime::from_seconds(9),
        }),
        settling: None,
        working: false,
        held: false,
        edits: Vec::new(),
        holds: Vec::new(),
    }
}

/// The post `id` from `side` that says `post`.
pub(in crate::execution::acp) fn post(id: i64, side: Side, post: NewPost) -> Post {
    Post {
        id,
        number: u32::try_from(id).unwrap(),
        created_at: shoal_protocol::time::UnixTime::from_seconds(id),
        side: Some(side),
        sender: Sender::User,
        space: None,
        post,
        files: Vec::new(),
        references: Vec::new(),
        edits: Vec::new(),
        in_chat: false,
        forwarded_to: None,
        invited: Vec::new(),
        alert: None,
    }
}

impl Asks for Scripted {
    fn tool_call(&self, call: ToolCall) -> BoxFuture<'_, Result<ToolCallVerdict>> {
        self.record(Asked::ToolCall(call.id));
        let given = lock(&self.verdicts).pop_front();
        Box::pin(async move {
            let Some((after, verdict)) = given else {
                return std::future::pending().await;
            };
            tokio::time::sleep(after).await;
            Ok(verdict?)
        })
    }

    fn approval(&self, number: ItemNumber) -> BoxFuture<'_, Result<ApprovalRequest>> {
        self.record(Asked::Approval(number));
        next(&self.approvals)
    }

    fn withdraw(&self, number: ItemNumber) -> BoxFuture<'_, Result<()>> {
        self.record(Asked::Withdraw(number));
        Box::pin(async { Ok(()) })
    }

    fn open_question(&self, name: String) -> BoxFuture<'_, Result<Thread>> {
        self.record(Asked::Open(name));
        let opening = self.opening;
        Box::pin(async move {
            tokio::time::sleep(opening).await;
            Ok(thread(Vec::new(), false))
        })
    }

    fn post(&self, posted_in: &Thread, asked: NewPost) -> BoxFuture<'_, Result<Thread>> {
        self.record(Asked::Post(Box::new(asked.clone())));
        let mut posts = posted_in.posts.clone();
        if !posts.is_empty() {
            posts.append(&mut lock(&self.racing));
        }
        let id = posts.last().map_or(1, |last| last.id + 1);
        posts.push(post(id, Side::Opener, asked));
        let posted = match self.refuses_post {
            true => Err(anyhow::anyhow!("the post is too large")),
            false => Ok(thread(posts, false)),
        };
        Box::pin(async move { posted })
    }

    /// The thread once the next scripted reply follows it, where that
    /// reply answers the post `after` as the daemon reads a reply: from
    /// the other side. A reply that answers nothing waits forever, as the
    /// daemon's wait would.
    fn await_post(&self, thread: &Thread, after: i64) -> BoxFuture<'_, Result<Thread>> {
        self.record(Asked::AwaitPost(after));
        let (posts, replied) = (thread.posts.clone(), next(&self.replies));
        Box::pin(async move {
            let reply = replied.await?;
            let resolved = reply.is_empty();
            let now = thread_after(posts, reply, resolved);
            let answers =
                (now.replies_to(after)).is_some_and(|mut replies| replies.next().is_some());
            match resolved || answers {
                true => Ok(now),
                false => std::future::pending().await,
            }
        })
    }

    fn resolve(&self, _thread: &Thread, outcome: OutcomeKind) -> BoxFuture<'_, Result<()>> {
        self.record(Asked::Resolve(outcome));
        Box::pin(async { Ok(()) })
    }
}

/// The thread of `posts` once `reply` follows them; an empty reply
/// resolves it.
fn thread_after(mut posts: Vec<Post>, reply: Vec<Post>, resolved: bool) -> Thread {
    posts.extend(reply);
    thread(posts, resolved)
}

/// The approval request a tool call waits for, as it stands with `status`.
pub(in crate::execution::acp) fn approval(
    status: shoal_protocol::approvals::DecisionStatus,
) -> ApprovalRequest {
    use shoal_protocol::approvals::{ActionSpecification, Specification, Target};
    use shoal_protocol::config::permissions::PermissionKey;
    let action = "run a tool call, call call-1";
    ApprovalRequest {
        number: ItemNumber {
            space: 4.into(),
            item: 3,
        },
        key: "asked".into(),
        space_id: "space".into(),
        space: None,
        space_removed: false,
        repository_id: None,
        target: Target::Action(PermissionKey::AgentToolCalls),
        name: action.into(),
        specification: Specification::Action(ActionSpecification {
            action: action.into(),
            repository: None,
            space: None,
            worktree: None,
            detail: None,
        }),
        lifetime: shoal_protocol::config::repo::Lifetime::Lease,
        reason: String::new(),
        status,
        created_at: shoal_protocol::time::UnixTime::from_seconds(1),
        decided_at: None,
        active: true,
        routed: false,
        decider: None,
        decidable: false,
        url: None,
        warnings: Vec::new(),
        operation: None,
        gate: None,
        order: 0,
    }
}
