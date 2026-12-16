//! The wrapper as the Agent Client Protocol client of the agent it runs: it
//! starts the agent's session, sends its first prompt and then its updates,
//! reports its turns and plan, has its requests decided, and cancels its
//! turn. See `docs/design/agents.md`.
mod advertisement;
mod answers;
mod asks;
mod conversation;
mod decide;
mod opening;
mod question;
mod reports;
mod session_file;
mod updates;

use std::{sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use futures_util::io::{AsyncRead, AsyncWrite};
use shoal_core::execution::recovery;
use shoal_protocol::space_names::SpaceSelector;
use tokio::{process::Child, sync::watch, task::JoinHandle};
use tokio_util::compat::{TokioAsyncReadCompatExt as _, TokioAsyncWriteCompatExt as _};

use crate::{caller::Caller, model::ExecutionPlan, state::AgentState};
pub(crate) use advertisement::recorded_advertisement;
use answers::{Interrupt, Interrupts, Unsettled};
use asks::Asks;
use conversation::Conversation;
use decide::Ended;
pub(crate) use opening::Opening;
use reports::{Report, Reports};
use updates::{Delivery, FromDaemon, Source};

/// How long a stop waits for the agent to end the turn it cancels before
/// it closes the agent's input.
const CANCEL_GRACE: Duration = Duration::from_secs(5);

/// The client of a running agent, which serves it until the agent exits or
/// the client ends.
pub(super) struct Client {
    task: JoinHandle<()>,
    session: watch::Receiver<Option<shoal_acp::Session>>,
    turn: watch::Receiver<bool>,
    interrupts: Interrupts,
    unsettled: Unsettled,
}

impl Client {
    /// Serve `child`, the agent `plan` runs, over its standard streams,
    /// starting its session as `opening` says. Its reports go to the daemon
    /// as the agent's execution's.
    pub(super) fn start(
        caller: Caller<'_>,
        plan: &ExecutionPlan,
        opening: &Opening,
        child: &mut Child,
    ) -> Result<Self> {
        let to_agent = (child.stdin.take()).context("the agent's input is no pipe")?;
        let from_agent = (child.stdout.take()).context("the agent's output is no pipe")?;
        let paths = caller.paths.in_space_scope(plan.scope_token.clone());
        let updates = Box::new(FromDaemon::new(paths.clone(), &plan.space));
        let space = SpaceSelector::id(&plan.space.id);
        let asks = Arc::new(asks::FromDaemon {
            paths: paths.clone(),
            space: space.clone(),
        });
        let reports = Reports::start(paths, space);
        let serving = Serving::new(opening, &plan.space.path, reports, updates, asks);
        let io = (to_agent.compat_write(), from_agent.compat());
        Ok(Self::serve(serving, io))
    }

    /// The client that `serving` makes of the agent at the other end of
    /// `io`.
    fn serve(
        serving: Serving,
        io: (
            impl AsyncWrite + Send + 'static,
            impl AsyncRead + Send + 'static,
        ),
    ) -> Self {
        let session = serving.sessions.subscribe();
        let turn = serving.turns.subscribe();
        let (interrupts, unsettled) = (serving.interrupts.clone(), serving.unsettled.clone());
        Self {
            task: tokio::spawn(serving.run(io)),
            session,
            turn,
            interrupts,
            unsettled,
        }
    }

    /// Ask the agent to end its running turn, if it runs one, which ends
    /// the requests the turn waits on.
    pub(super) fn cancel_turn(&self) {
        if !*self.turn.borrow() {
            return;
        }
        self.interrupts.interrupt(Interrupt::Cancelled);
        if let Some(session) = &*self.session.borrow()
            && let Err(error) = session.cancel()
        {
            eprintln!("shoal: {error:#}");
        }
    }

    /// End the agent's session before its process stops: cancel its turn,
    /// wait up to [`CANCEL_GRACE`] for the turn to end, settle its
    /// requests, then close the agent's input.
    pub(super) async fn end(&self) {
        self.cancel_turn();
        let mut turn = self.turn.clone();
        let _ = tokio::time::timeout(CANCEL_GRACE, turn.wait_for(|running| !running)).await;
        self.settle().await;
        self.task.abort();
    }

    /// End the agent's requests as the end of its turn does, and wait for
    /// each to withdraw what it leaves open, which each request to the
    /// daemon bounds. The agent's own exit settles them too.
    pub(super) async fn settle(&self) {
        self.interrupts.end();
        self.unsettled.settled().await;
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// What serves the agent, and what it tells about the session.
struct Serving {
    conversation: Arc<Conversation>,
    reports: Reports,
    updates: Box<dyn Source>,
    sessions: watch::Sender<Option<shoal_acp::Session>>,
    turns: watch::Sender<bool>,
    interrupts: Interrupts,
    unsettled: Unsettled,
    setup: shoal_acp::Setup,
    opening: Opening,
}

impl Serving {
    /// What serves an agent in `directory`, starting its session as
    /// `opening` says, prompting it with what `updates` holds, having
    /// `asks` decide its requests, and tells `reports` of it.
    fn new(
        opening: &Opening,
        directory: &std::path::Path,
        reports: Reports,
        updates: Box<dyn Source>,
        asks: Arc<dyn Asks>,
    ) -> Self {
        let (interrupts, unsettled) = (Interrupts::new(), Unsettled::new());
        let conversation = Conversation::new(
            &opening.sessions,
            reports.clone(),
            asks,
            interrupts.clone(),
            unsettled.clone(),
        );
        Self {
            conversation: Arc::new(conversation),
            reports,
            updates,
            sessions: watch::Sender::new(None),
            turns: watch::Sender::new(false),
            interrupts,
            unsettled,
            setup: opening.setup(directory),
            opening: opening.clone(),
        }
    }

    /// Serve the agent over `io` until it exits.
    async fn run(
        self,
        io: (
            impl AsyncWrite + Send + 'static,
            impl AsyncRead + Send + 'static,
        ),
    ) {
        let handler: Arc<dyn shoal_acp::Handler> = self.conversation.clone();
        let served = shoal_acp::connect(io, handler, async |agent| self.converse(agent).await);
        if let Err(error) = served.await {
            eprintln!("shoal: {error:#}");
        }
    }

    /// Start the agent's session as its opening says, set its options and
    /// send its first prompt, then go on serving it with its updates. An
    /// agent that starts no session, or cannot take its options, gets its
    /// input closed, which ends it, and its coordinator hears why.
    async fn converse(&self, agent: shoal_acp::Agent) {
        let started = match agent.start(self.setup.clone()).await {
            Ok(started) => started,
            Err(error) => return self.refuse(&format!("{error:#}")),
        };
        let session = started.session;
        let valid = recovery::valid_session(session.id());
        self.conversation.open_file(valid.then_some(session.id()));
        if valid {
            self.reports
                .send(Report::Session(session.id().to_owned().into()));
        }
        if let Err(refusal) = self.set_options(&session, started.options).await {
            return self.refuse(&refusal);
        }
        self.sessions.send_replace(Some(session.clone()));
        let opening = &self.opening;
        let prompt = decide::opening_prompt(
            (&opening.origin, started.began),
            (&opening.instructions, opening.prompt.as_deref()),
            started.took_instructions,
            |previous| opening.session_file(previous),
        );
        match prompt {
            Some(prompt) => self.start_turn(&session, prompt).await,
            // The agent waits for its first turn, which its updates start.
            None => self.reports.send(Report::State(AgentState::Idle)),
        }
        self.deliver_updates(&session).await;
    }

    /// Set the options of `session`, which starts with `options`, that run
    /// it with the model and effort of its opening, or say why it cannot
    /// run so. Each value is looked up among the options the agent offers
    /// after the one before it is set.
    async fn set_options(
        &self,
        session: &shoal_acp::Session,
        mut options: Vec<shoal_acp::ConfigOption>,
    ) -> Result<(), String> {
        for wanted in decide::wanted_settings(&self.opening.model) {
            let (option, value) = decide::option_value(&options, wanted)?;
            let set = session.set_option(&option, &value).await;
            options = set.map_err(|error| format!("{error:#}"))?;
        }
        Ok(())
    }

    /// Tell the agent's coordinator that Shoal ends the agent for `reason`.
    fn refuse(&self, reason: &str) {
        eprintln!("shoal: {reason}");
        let alert = format!("Shoal ended the agent, since {reason}.");
        self.reports.send(Report::Alert(alert));
    }

    /// Prompt the idle agent with its updates each time they wait, until
    /// the agent goes. ACP v1 takes one prompt at a time, so updates that
    /// arrive during a turn wait for its end and go in the next prompt.
    async fn deliver_updates(&self, session: &shoal_acp::Session) {
        let mut empty_wakes = 0;
        loop {
            self.updates.await_due().await;
            match self.updates.take().await {
                Some(delivery) => {
                    empty_wakes = 0;
                    self.deliver(session, delivery).await;
                }
                // A wake can find nothing to take, as when a new alert
                // starts its messages settling again. Look again later.
                None => {
                    tokio::time::sleep(decide::empty_wake_delay(empty_wakes)).await;
                    empty_wakes = empty_wakes.saturating_add(1);
                }
            }
        }
    }

    /// Prompt `session` with `delivery`'s updates, which count as delivered
    /// once the agent answers the prompt. The SDK only queues a prompt, so
    /// one the agent never answered, as when it exited, may not have
    /// reached it, and its updates wait for the agent's restore.
    async fn deliver(&self, session: &shoal_acp::Session, delivery: Delivery) {
        if self.turn(session, delivery.prompt).await.answered() {
            delivery.acknowledge.await;
        }
    }

    /// Report a turn started, then prompt `session` with `prompt` in it.
    async fn start_turn(&self, session: &shoal_acp::Session, prompt: String) {
        self.reports.send(Report::State(AgentState::Working));
        self.turn(session, prompt).await;
    }

    /// Prompt `session` with `prompt`, in a turn reported as started,
    /// report the turn until it ends, and return how it ended. The turn's
    /// end ends the requests it left waiting.
    async fn turn(&self, session: &shoal_acp::Session, prompt: String) -> Ended {
        self.interrupts.begin();
        self.turns.send_replace(true);
        let ended = decide::ended(&session.prompt(prompt).await);
        self.interrupts.interrupt(Interrupt::TurnEnded);
        self.report_end(&ended);
        self.turns.send_replace(false);
        ended
    }

    /// Report the end of a turn that `ended` so.
    fn report_end(&self, ended: &Ended) {
        let final_message = decide::final_message(&self.conversation.take_message());
        match ended {
            Ended::Idle => self.reports.send(Report::TurnEnded(final_message)),
            Ended::Refused => {
                self.reports.send(Report::TurnEnded(final_message));
                let refused = "The agent refused to continue its turn.".to_owned();
                self.reports.send(Report::Alert(refused));
            }
            Ended::Failed(error) => {
                eprintln!("shoal: the agent's turn failed: {error}");
                self.reports.send(Report::TurnFailed);
            }
            Ended::Cancelled | Ended::Disconnected => {}
        }
    }
}

#[cfg(test)]
mod tests;
