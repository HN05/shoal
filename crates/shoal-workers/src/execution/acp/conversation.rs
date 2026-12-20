use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use futures_util::future::BoxFuture;
use shoal_acp::{Elicitation, ElicitationAnswer, Message, Permission, PermissionAnswer, Update};

use super::{
    answers::{self, Interrupts, Unsettled},
    asks::Asks,
    decide,
    reports::{Report, Reports},
    session_file::SessionFile,
};
use crate::state::AgentState;

pub(super) struct Conversation {
    file: Mutex<SessionFile>,
    reports: Reports,
    asks: Arc<dyn Asks>,
    interrupts: Interrupts,
    unsettled: Unsettled,
    awaiting: Awaiting,
    message: Mutex<String>,
}

impl Conversation {
    pub(super) fn new(
        sessions: &Path,
        reports: Reports,
        asks: Arc<dyn Asks>,
        interrupts: Interrupts,
        unsettled: Unsettled,
    ) -> Self {
        Self {
            file: Mutex::new(SessionFile::new(sessions)),
            reports,
            asks,
            interrupts,
            unsettled,
            awaiting: Awaiting::default(),
            message: Mutex::default(),
        }
    }

    /// Nowhere when it has no ID that names a file.
    pub(super) fn open_file(&self, id: Option<&str>) {
        self.file().open(id);
    }

    fn file(&self) -> std::sync::MutexGuard<'_, SessionFile> {
        self.file.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next turn starts without it.
    pub(super) fn take_message(&self) -> String {
        std::mem::take(&mut self.message.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// `answer`, or `failed` where it fails, while which the agent waits,
    /// and after which it works on once no other request of its turn waits,
    /// unless an interrupt came first, which ends its turn.
    fn waiting<T: Send + 'static>(
        &self,
        answer: impl std::future::Future<Output = T> + Send + 'static,
        failed: T,
    ) -> BoxFuture<'static, T> {
        let (reports, interrupts) = (self.reports.clone(), self.interrupts.clone());
        // A request of a closed turn is interrupted at once, and leaves the
        // agent's state to the turn's end.
        let reporting = !interrupts.closed();
        let turn = interrupts.count();
        let awaiting = self.awaiting.clone();
        if reporting {
            reports.send(Report::State(AgentState::Waiting));
            awaiting.begin(turn);
        }
        let answer = self.unsettled.answer(answer, failed);
        Box::pin(async move {
            let answer = answer.await;
            if reporting && awaiting.answered(turn) && interrupts.count() == turn {
                reports.send(Report::State(AgentState::Working));
            }
            answer
        })
    }
}

/// A request of an earlier turn, which still withdraws what it left open, waits
/// for no input.
#[derive(Clone, Default)]
struct Awaiting(Arc<Mutex<(usize, usize)>>);

impl Awaiting {
    fn begin(&self, turn: usize) {
        let mut awaiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if awaiting.0 != turn {
            *awaiting = (turn, 0);
        }
        awaiting.1 += 1;
    }

    /// Returns whether none of that turn, still the latest, waits now.
    fn answered(&self, turn: usize) -> bool {
        let mut awaiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if awaiting.0 != turn {
            return false;
        }
        awaiting.1 = awaiting.1.saturating_sub(1);
        awaiting.1 == 0
    }
}

impl shoal_acp::Handler for Conversation {
    fn record(&self, method: &str, message: Message) {
        let line = session_line(method, message, crate::time::UnixTime::now());
        self.file().record(line);
    }

    fn update(&self, update: Update) {
        match update {
            Update::Plan(plan) => {
                if let Some(steps) = decide::steps(plan) {
                    self.reports.send(Report::Steps(steps));
                }
            }
            Update::AgentMessage(text) => {
                let mut message = self.message.lock().unwrap_or_else(PoisonError::into_inner);
                message.push_str(&text);
            }
            Update::Other => {}
        }
    }

    fn permission(&self, request: Permission) -> BoxFuture<'static, PermissionAnswer> {
        let interrupted = self.interrupts.next();
        let answer = answers::permission(self.asks.clone(), request, interrupted);
        self.waiting(answer, PermissionAnswer::Cancelled)
    }

    fn elicitation(&self, request: Elicitation) -> BoxFuture<'static, ElicitationAnswer> {
        let interrupted = self.interrupts.next();
        let answer = answers::elicitation(self.asks.clone(), request, interrupted);
        self.waiting(answer, ElicitationAnswer::Cancel)
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        self.file().finish();
    }
}

fn session_line(method: &str, message: Message, at: crate::time::UnixTime) -> serde_json::Value {
    let (key, value) = match message {
        Message::Params(params) => ("params", params),
        Message::Result(result) => ("result", result),
        Message::Error(error) => ("error", error),
    };
    let mut line = serde_json::Map::new();
    line.insert("timestamp".into(), at.utc_rfc3339().into());
    line.insert("method".into(), method.into());
    line.insert(key.into(), value);
    line.into()
}

#[cfg(test)]
mod tests;
