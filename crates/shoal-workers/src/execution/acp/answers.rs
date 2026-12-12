//! How the wrapper answers an ACP agent's permission requests and
//! elicitations: through the daemon, until they are decided or the turn
//! that made them ends.
use std::{future::Future, sync::Arc, time::Duration};

use backon::ExponentialBuilder;
use futures_util::FutureExt as _;
use shoal_acp::{Elicitation, ElicitationAnswer, Permission, PermissionAnswer};
use shoal_protocol::{
    approvals::ApprovalRequest,
    protocol::RemoteError,
    threads::{NewPost, OutcomeKind, Thread},
    tool_calls::ToolCall,
    tool_calls::ToolCallVerdict,
};
use shoal_retry::Delays;
use tokio::sync::watch;

use super::{asks::Asks, decide, question};
use crate::execution::wake::RETRY_INTERVAL;

/// How often a tool call that waits for its approval request reads it.
const APPROVAL_POLL: Duration = Duration::from_secs(2);

/// The waits of a request before it asks a daemon it could not reach
/// again. They are spread, so the agents of a restarted daemon do not all
/// ask at once.
fn daemon_retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(RETRY_INTERVAL)
        .with_jitter()
}

/// What ends the agent's waiting requests before they are answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Interrupt {
    /// The client cancelled the agent's turn.
    Cancelled,
    /// The agent's turn ended.
    TurnEnded,
}

/// The interrupts of the agent's turns in order. The first of a turn
/// closes it until the next turn begins, so that a request the agent sent
/// before it learned of a cancel is interrupted too. The client's end
/// closes every turn.
#[derive(Clone)]
pub(super) struct Interrupts(watch::Sender<Interrupted>);

#[derive(Debug, Clone, Default)]
struct Interrupted {
    sequence: Vec<Interrupt>,
    /// The interrupt that closed the running turn.
    closing: Option<Interrupt>,
    ended: bool,
}

impl Interrupts {
    pub(super) fn new() -> Self {
        Self(watch::Sender::new(Interrupted::default()))
    }

    pub(super) fn interrupt(&self, interrupt: Interrupt) {
        self.0.send_modify(|interrupted| {
            interrupted.sequence.push(interrupt);
            interrupted.closing.get_or_insert(interrupt);
        });
    }

    /// A turn begins, whose requests wait for an interrupt of their own,
    /// unless the client ended.
    pub(super) fn begin(&self) {
        self.0.send_modify(|interrupted| {
            if !interrupted.ended {
                interrupted.closing = None;
            }
        });
    }

    /// End every request as the end of a turn does, the requests made
    /// from now on too.
    pub(super) fn end(&self) {
        self.interrupt(Interrupt::TurnEnded);
        self.0.send_modify(|interrupted| interrupted.ended = true);
    }

    /// Whether an interrupt closed the running turn, which interrupts its
    /// requests at once.
    pub(super) fn closed(&self) -> bool {
        self.0.borrow().closing.is_some()
    }

    /// How many interrupts there have been.
    pub(super) fn count(&self) -> usize {
        self.0.borrow().sequence.len()
    }

    /// The first interrupt from now on, however many follow it before it
    /// is read; at once the one that closed the running turn.
    pub(super) fn next(&self) -> impl Future<Output = Interrupt> + Send + 'static {
        let mut receiver = self.0.subscribe();
        let (start, closing) = {
            let now = receiver.borrow();
            (now.sequence.len(), now.closing)
        };
        async move {
            if let Some(closing) = closing {
                return closing;
            }
            let reached = receiver
                .wait_for(|interrupted| interrupted.sequence.len() > start)
                .await;
            // A client that is gone ends every turn.
            (reached.ok())
                .and_then(|interrupted| interrupted.sequence.get(start).copied())
                .unwrap_or(Interrupt::TurnEnded)
        }
    }
}

/// The agent's requests still being answered. The client lets them finish
/// before it ends, so that each withdraws what it leaves open.
#[derive(Clone)]
pub(super) struct Unsettled(watch::Sender<usize>);

impl Unsettled {
    pub(super) fn new() -> Self {
        Self(watch::Sender::new(0))
    }

    /// `answer`, run in a task of its own that ending the connection that
    /// asked does not cut short; `failed` where the task fails.
    pub(super) fn answer<T: Send + 'static>(
        &self,
        answer: impl Future<Output = T> + Send + 'static,
        failed: T,
    ) -> impl Future<Output = T> + Send + 'static {
        let counted = Counted::new(&self.0);
        let task = tokio::spawn(async move {
            let _counted = counted;
            answer.await
        });
        async move { task.await.unwrap_or(failed) }
    }

    /// Once no request is being answered.
    pub(super) async fn settled(&self) {
        let mut count = self.0.subscribe();
        let _ = count.wait_for(|count| *count == 0).await;
    }
}

/// One request counted among those being answered while it lives.
struct Counted(watch::Sender<usize>);

impl Counted {
    fn new(count: &watch::Sender<usize>) -> Self {
        count.send_modify(|count| *count += 1);
        Self(count.clone())
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.send_modify(|count| *count -= 1);
    }
}

/// The answer to the permission request `request`: the option its tool
/// call's verdict picks, or a cancel once `interrupted`, which withdraws
/// the approval request it waits for.
pub(super) async fn permission(
    asks: Arc<dyn Asks>,
    request: Permission,
    interrupted: impl Future<Output = Interrupt>,
) -> PermissionAnswer {
    let call = decide::tool_call(&request);
    let mut settling = Settling::Asking;
    let mut retries = Delays::new(daemon_retries());
    tokio::pin!(interrupted);
    if interrupted.as_mut().now_or_never().is_some() {
        return PermissionAnswer::Cancelled;
    }
    loop {
        let next = {
            let step = settling.next(&*asks, &call, &mut retries);
            tokio::pin!(step);
            tokio::select! {
                _ = &mut interrupted => {
                    // The daemon goes on with a verdict it was asked for, so
                    // wait for it to withdraw the request it leaves pending.
                    let pending = match &settling {
                        Settling::Asking => step.await.pending(),
                        _ => settling.pending(),
                    };
                    if let Some(pending) = pending {
                        withdraw(&*asks, &pending).await;
                    }
                    return PermissionAnswer::Cancelled;
                }
                next = &mut step => next,
            }
        };
        settling = next;
        if let Settling::Decided(allowed) = settling {
            return decide::permission(&request, allowed);
        }
    }
}

/// Where a tool call's verdict stands.
enum Settling {
    /// The daemon is asked for its verdict.
    Asking,
    /// It asks again once the daemon can be reached.
    Retrying,
    /// It waits for the decision of this approval request.
    Waiting(Box<ApprovalRequest>),
    /// It is allowed, or not.
    Decided(bool),
}

impl Settling {
    /// Where it stands after its next step.
    async fn next(&self, asks: &dyn Asks, call: &ToolCall, retries: &mut Delays) -> Self {
        match self {
            Self::Asking => match asks.tool_call(call.clone()).await {
                Ok(verdict) => {
                    retries.reset();
                    match verdict {
                        ToolCallVerdict::Allow => Self::Decided(true),
                        ToolCallVerdict::Reject => Self::Decided(false),
                        ToolCallVerdict::Pending(request) => Self::Waiting(request),
                    }
                }
                Err(error) if error.downcast_ref::<RemoteError>().is_some() => {
                    eprintln!("shoal: the daemon refuses the agent's tool call: {error:#}");
                    Self::Decided(false)
                }
                Err(error) => {
                    eprintln!("shoal: cannot ask about the agent's tool call: {error:#}");
                    Self::Retrying
                }
            },
            Self::Retrying => {
                tokio::time::sleep(retries.take()).await;
                Self::Asking
            }
            Self::Waiting(pending) => {
                tokio::time::sleep(APPROVAL_POLL).await;
                match asks.approval(pending.number).await {
                    Ok(now) => match decide::decided(pending, &now) {
                        decide::Decided::Waiting => Self::Waiting(pending.clone()),
                        // Asking again uses the approval up.
                        decide::Decided::Approved => Self::Asking,
                        decide::Decided::Refused => Self::Decided(false),
                    },
                    Err(error) => {
                        let number = pending.number.approval();
                        eprintln!("shoal: cannot read approval {number}: {error:#}");
                        Self::Waiting(pending.clone())
                    }
                }
            }
            Self::Decided(allowed) => Self::Decided(*allowed),
        }
    }

    /// The approval request it waits for.
    fn pending(&self) -> Option<Box<ApprovalRequest>> {
        match self {
            Self::Waiting(pending) => Some(pending.clone()),
            _ => None,
        }
    }
}

async fn withdraw(asks: &dyn Asks, pending: &ApprovalRequest) {
    if let Err(error) = asks.withdraw(pending.number).await {
        let number = pending.number.approval();
        eprintln!("shoal: cannot withdraw approval {number}: {error:#}");
    }
}

/// The answer to the elicitation `request`, asked as a question to the
/// coordinator: the reply there, or once `interrupted`, a cancel for a
/// cancelled turn and a decline for an ended one, which withdraws the
/// question. A request this client cannot ask is declined.
pub(super) async fn elicitation(
    asks: Arc<dyn Asks>,
    request: Elicitation,
    interrupted: impl Future<Output = Interrupt>,
) -> ElicitationAnswer {
    let Some(form) = request.form.filter(question::askable) else {
        return ElicitationAnswer::Decline;
    };
    let (name, post) = question::question(&request.message, &form);
    tokio::pin!(interrupted);
    if let Some(interrupt) = interrupted.as_mut().now_or_never() {
        return interrupted_answer(interrupt);
    }
    let asking = ask(&*asks, name, post);
    tokio::pin!(asking);
    let asked = tokio::select! {
        interrupt = &mut interrupted => {
            // The daemon goes on opening the thread, so wait for it to
            // withdraw the question.
            if let Ok(thread) = asking.await {
                resolve(&*asks, &thread, OutcomeKind::Withdrawn).await;
            }
            return interrupted_answer(interrupt);
        }
        asked = &mut asking => asked,
    };
    let thread = match asked {
        Ok(thread) => thread,
        Err(error) => {
            eprintln!("shoal: cannot ask the agent's question: {error:#}");
            return ElicitationAnswer::Decline;
        }
    };
    tokio::select! {
        interrupt = &mut interrupted => {
            resolve(&*asks, &thread, OutcomeKind::Withdrawn).await;
            interrupted_answer(interrupt)
        }
        answer = answer_in(&*asks, &form, &thread) => answer,
    }
}

/// The answer to `form` in `thread`, the question that asks for it, once
/// it is given or the thread is resolved. A reply that gives none, such as
/// the coordinator's own question, gets a reminder that the agent reads
/// only the form, whose replies the wrapper then waits for.
async fn answer_in(asks: &dyn Asks, form: &shoal_acp::Form, thread: &Thread) -> ElicitationAnswer {
    let asked = thread.posts.last().map_or(0, |post| post.id);
    let (mut current, mut after) = (thread.clone(), asked);
    let mut retries = Delays::new(daemon_retries());
    loop {
        let now = match asks.await_post(&current, after).await {
            Ok(now) => now,
            Err(error) => {
                eprintln!("shoal: cannot read the reply to the agent's question: {error:#}");
                tokio::time::sleep(retries.take()).await;
                continue;
            }
        };
        retries.reset();
        if let Some(answer) = answered(asks, form, &now, asked).await {
            return answer;
        }
        current = now;
        let reminded = match asks.post(&current, question::reminder()).await {
            Ok(reminded) => reminded,
            Err(error) => {
                eprintln!("shoal: cannot remind the coordinator of the form: {error:#}");
                tokio::time::sleep(retries.take()).await;
                continue;
            }
        };
        // The answer may have come before the reminder, which waits only
        // for later replies.
        if let Some(answer) = answered(asks, form, &reminded, asked).await {
            return answer;
        }
        after = reminded.posts.last().map_or(after, |post| post.id);
        current = reminded;
    }
}

/// The answer `thread` gives to `form`'s question post `asked`, with the
/// thread resolved as answered where it is still open; none while it
/// waits for one.
async fn answered(
    asks: &dyn Asks,
    form: &shoal_acp::Form,
    thread: &Thread,
    asked: i64,
) -> Option<ElicitationAnswer> {
    let answer = question::reply(form, thread, asked)?;
    if thread.resolution.is_none() {
        resolve(asks, thread, OutcomeKind::Answered).await;
    }
    Some(answer)
}

/// The question named `name` that asks `post`, as posted. A question
/// whose post fails is withdrawn, so that no empty question stays open.
async fn ask(asks: &dyn Asks, name: String, post: NewPost) -> anyhow::Result<Thread> {
    let thread = asks.open_question(name).await?;
    let posted = asks.post(&thread, post).await;
    if posted.is_err() {
        resolve(asks, &thread, OutcomeKind::Withdrawn).await;
    }
    posted
}

fn interrupted_answer(interrupt: Interrupt) -> ElicitationAnswer {
    match interrupt {
        Interrupt::Cancelled => ElicitationAnswer::Cancel,
        Interrupt::TurnEnded => ElicitationAnswer::Decline,
    }
}

async fn resolve(asks: &dyn Asks, thread: &Thread, outcome: OutcomeKind) {
    if let Err(error) = asks.resolve(thread, outcome).await {
        let number = thread.number.thread();
        eprintln!("shoal: cannot resolve thread {number}: {error:#}");
    }
}

#[cfg(test)]
mod tests;
