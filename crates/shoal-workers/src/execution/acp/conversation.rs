//! What the wrapper does with what an ACP agent sends while it serves it:
//! it writes the conversation to the session file, reports the agent's state
//! and plan, and answers its requests.
use std::{
    path::Path,
    sync::{Mutex, PoisonError},
};

use futures_util::future::BoxFuture;
use shoal_acp::{Elicitation, ElicitationAnswer, Message, Permission, PermissionAnswer, Update};

use super::{
    decide,
    reports::{Report, Reports},
    session_file::SessionFile,
};
use crate::state::AgentState;

pub(super) struct Conversation {
    file: Mutex<SessionFile>,
    reports: Reports,
    /// The agent's message in the running turn so far.
    message: Mutex<String>,
}

impl Conversation {
    /// The conversation written to a file in `sessions` once
    /// [`Self::open_file`] names it, which it reports with `reports`.
    pub(super) fn new(sessions: &Path, reports: Reports) -> Self {
        Self {
            file: Mutex::new(SessionFile::new(sessions)),
            reports,
            message: Mutex::default(),
        }
    }

    /// Write the conversation to the file of session `id`, or nowhere when
    /// it has no ID that names a file.
    pub(super) fn open_file(&self, id: Option<&str>) {
        self.file().open(id);
    }

    fn file(&self) -> std::sync::MutexGuard<'_, SessionFile> {
        self.file.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The agent's message in the turn that ended, which the next turn
    /// starts without.
    pub(super) fn take_message(&self) -> String {
        std::mem::take(&mut self.message.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// `answer`, while which the agent waits.
    fn waiting<T>(
        &self,
        answer: impl std::future::Future<Output = T> + Send + 'static,
    ) -> BoxFuture<'static, T> {
        self.reports.send(Report::State(AgentState::Waiting));
        let reports = self.reports.clone();
        Box::pin(async move {
            let answer = answer.await;
            reports.send(Report::State(AgentState::Working));
            answer
        })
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
        self.waiting(std::future::ready(decide::permission(&request)))
    }

    fn elicitation(&self, _request: Elicitation) -> BoxFuture<'static, ElicitationAnswer> {
        self.waiting(std::future::ready(ElicitationAnswer::Decline))
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        self.file().finish();
    }
}

/// One line of the session file: `message` of the conversation by its ACP
/// `method`, as the wrapper saw it `at`.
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
