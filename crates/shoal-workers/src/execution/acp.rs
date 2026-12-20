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

/// How long a stop waits for the agent to end the turn it cancels before it
/// closes the agent's input.
const CANCEL_GRACE: Duration = Duration::from_secs(5);

pub(super) struct Client {
    task: JoinHandle<()>,
    session: watch::Receiver<Option<shoal_acp::Session>>,
    turn: watch::Receiver<bool>,
    interrupts: Interrupts,
    unsettled: Unsettled,
}

impl Client {
    /// The client's reports go to the daemon as the agent's execution's.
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

    /// Ends the requests the turn waits on.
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

    /// Cancels its turn, waits up to [`CANCEL_GRACE`] for the turn to end,
    /// settles its requests, then closes the agent's input.
    pub(super) async fn end(&self) {
        self.cancel_turn();
        let mut turn = self.turn.clone();
        let _ = tokio::time::timeout(CANCEL_GRACE, turn.wait_for(|running| !running)).await;
        self.settle().await;
        self.task.abort();
    }

    /// Waits for each request to withdraw what it leaves open, which each
    /// request to the daemon bounds. The agent's own exit settles them too.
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

    /// An agent that starts no session, or cannot take its options, gets its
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

    /// Each value is looked up among the options the agent offers after the one
    /// before it is set.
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

    fn refuse(&self, reason: &str) {
        eprintln!("shoal: {reason}");
        let alert = format!("Shoal ended the agent, since {reason}.");
        self.reports.send(Report::Alert(alert));
    }

    /// ACP v1 takes one prompt at a time, so updates that arrive during a turn
    /// wait for its end and go in the next prompt.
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

    /// The updates count as delivered once the agent answers the prompt. The
    /// SDK only queues a prompt, so one the agent never answered, as when it
    /// exited, may not have reached it, and its updates wait for the agent's
    /// restore.
    async fn deliver(&self, session: &shoal_acp::Session, delivery: Delivery) {
        if self.turn(session, delivery.prompt).await.answered() {
            delivery.acknowledge.await;
        }
    }

    async fn start_turn(&self, session: &shoal_acp::Session, prompt: String) {
        self.reports.send(Report::State(AgentState::Working));
        self.turn(session, prompt).await;
    }

    /// The turn's end ends the requests it left waiting.
    async fn turn(&self, session: &shoal_acp::Session, prompt: String) -> Ended {
        self.interrupts.begin();
        self.turns.send_replace(true);
        let ended = decide::ended(&session.prompt(prompt).await);
        self.interrupts.interrupt(Interrupt::TurnEnded);
        self.report_end(&ended);
        self.turns.send_replace(false);
        ended
    }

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
