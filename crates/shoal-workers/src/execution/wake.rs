//! The wrapper tells the daemon first, so the keys do not count as the user's.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use std::time::Duration;

use anyhow::{Context as _, Result};
use backon::ExponentialBuilder;
use shoal_retry::Delays;
use tokio::time::Instant;

use crate::{
    agent_hooks::delivery::Inbox,
    agents::PromptWake,
    caller::Caller,
    client::connection::CommandPaths,
    model::ExecutionPlan,
    protocol::{AgentMethod, WakeEnd},
    terminal::PromptSession,
    wrapper_requests,
};
use shoal_protocol::executions::NewSession;
use shoal_protocol::space_names::SpaceSelector;

/// Prompts until dropped, when the agent's process ends.
pub(super) struct Waker(tokio::task::JoinHandle<()>);

impl Drop for Waker {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Clone)]
pub(super) struct Wake {
    session: PromptSession,
    when: PromptWake,
}

/// A detached launch has no terminal, though it may inherit a session's name.
pub(super) fn session(
    integration: Option<crate::ai::IntegrationKind>,
    mode: &super::Mode,
    env: &crate::env::Environment,
) -> Option<Wake> {
    let when = integration.and_then(crate::agents::prompt_wake)?;
    if matches!(mode, super::Mode::Detached { .. }) {
        return None;
    }
    Some(Wake {
        session: PromptSession::current(env)?,
        when,
    })
}

/// How the new session an agent opens as `opened` opens for the daemon: at
/// an empty prompt the wrapper cannot prompt, the user starts its first
/// turn. The wrapper prompts a terminal agent with a `wake` session, and an
/// ACP agent, which takes its updates as prompts.
pub(super) fn reported_opening(
    opened: NewSession,
    wake: Option<&Wake>,
    mode: &super::Mode,
) -> NewSession {
    let prompts = wake.is_some() || mode.acp().is_some();
    match opened {
        NewSession::Unprompted if !prompts => NewSession::AwaitsUser,
        opened => opened,
    }
}

pub(super) fn start(caller: Caller<'_>, plan: &ExecutionPlan, wake: Wake) -> Waker {
    let (paths, env) = (caller.paths.clone(), caller.env.clone());
    let (workspace, execution) = (plan.space.id.clone(), plan.id.clone());
    let inbox = Inbox::of(&plan.space);
    let hooked = (wake.when == PromptWake::WhenHookCannot).then(|| plan.id.clone());
    Waker(tokio::spawn(async move {
        // A host that needs the instance refuses prompts without it.
        let session = match wake.session.clone().pinned(&env).await {
            Ok(session) => session,
            Err(error) => {
                let failure = error.context("cannot identify the agent's session");
                if !report_failure(&paths, &workspace, &failure).await {
                    eprintln!("shoal: {failure:#}");
                }
                wake.session
            }
        };
        prompt_when_due(&paths, &workspace, hooked, || async {
            report_typing(&paths, &workspace, &execution).await;
            let Some(prompt) = waking_prompt(&paths, &inbox).await? else {
                return Ok(Prompt::Skipped);
            };
            session.submit(&prompt).await?;
            Ok(Prompt::Sent)
        })
        .await
    }))
}

enum Prompt {
    Sent,
    Skipped,
}

/// None while none wait.
async fn waking_prompt(paths: &CommandPaths, inbox: &Inbox) -> Result<Option<String>> {
    if !inbox.waiting(paths).await? {
        return Ok(None);
    }
    Ok(inbox.wake_prompt(&inbox.updates(paths).await?))
}

async fn prompt_when_due<S>(
    paths: &CommandPaths,
    space: &SpaceId,
    hooked: Option<ExecutionId>,
    submit: impl Fn() -> S,
) where
    S: Future<Output = Result<Prompt>>,
{
    loop {
        retry_wake(paths, space, || async {
            await_wake(paths, space, true, hooked.clone()).await;
            if let Prompt::Sent = submit().await.context("cannot submit the wake prompt")? {
                await_wake(paths, space, false, hooked.clone()).await;
            }
            Ok(())
        })
        .await;
    }
}

pub(super) async fn await_wake(
    paths: &CommandPaths,
    space: &SpaceId,
    due: bool,
    hooked: Option<ExecutionId>,
) {
    let waiting = if due {
        "cannot wait for updates"
    } else {
        "cannot wait for the agent to take updates"
    };
    retry_wake(paths, space, || async {
        let wait = AgentMethod::AwaitAgentWake {
            workspace: SpaceSelector::id(space),
            due,
            hooked: hooked.clone(),
        };
        wrapper_requests::send(paths, wait).await.context(waiting)
    })
    .await;
}

fn wake_retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(RETRY_INTERVAL)
        .with_jitter()
}

async fn retry_wake<F>(paths: &CommandPaths, space: &SpaceId, attempt: impl Fn() -> F)
where
    F: Future<Output = Result<()>>,
{
    let mut delays = Delays::new(wake_retries());
    let mut reports = FailureReports::default();
    let mut printed = false;
    while let Err(error) = attempt().await {
        if !reports.report(paths, space, &error).await && !printed {
            eprintln!("shoal: {error:#}");
            printed = true;
        }
        tokio::time::sleep(delays.take()).await;
    }
}

/// The reports of a failure that goes on. The daemon forgets one once the
/// agent starts a turn, and the wrapper hears of no turn, so it reports again
/// for the agent's next idle stretch.
#[derive(Default)]
pub(super) struct FailureReports(Option<Instant>);

impl FailureReports {
    /// Whether the daemon has a recent report of the failure.
    pub(super) async fn report(
        &mut self,
        paths: &CommandPaths,
        space: &SpaceId,
        failure: &anyhow::Error,
    ) -> bool {
        if (self.0).is_some_and(|reported| reported.elapsed() < REPORT_INTERVAL) {
            return true;
        }
        let reported = report_failure(paths, space, failure).await;
        self.0 = reported.then(Instant::now);
        reported
    }
}

const REPORT_INTERVAL: Duration = Duration::from_secs(5 * 60);

async fn report_failure(paths: &CommandPaths, space: &SpaceId, failure: &anyhow::Error) -> bool {
    let error = shoal_text::cut_middle(&format!("{failure:#}"), 2048).into_owned();
    let report = AgentMethod::ReportWakeEnd {
        space: SpaceSelector::id(space),
        ended: WakeEnd::Failed { error },
    };
    wrapper_requests::send_report(paths, report).await
}

/// A failed report stays quiet, as the wrapper's other reports do.
async fn report_typing(paths: &CommandPaths, workspace: &SpaceId, execution: &ExecutionId) {
    let report = AgentMethod::ReportTyping {
        workspace: SpaceSelector::id(workspace),
        execution: execution.clone(),
    };
    wrapper_requests::send_report(paths, report).await;
}

pub(super) const RETRY_INTERVAL: Duration = Duration::from_secs(30);

#[cfg(test)]
pub(super) mod tests;
