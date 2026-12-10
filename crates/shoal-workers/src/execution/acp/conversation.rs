//! What the wrapper does with what an ACP agent sends while it serves it:
//! it writes the conversation to the session file, reports the agent's state
//! and plan, and answers its requests.
use std::{
    fs::File,
    io::Write as _,
    path::Path,
    sync::{Mutex, PoisonError},
};

use futures_util::future::BoxFuture;
use shoal_acp::{Elicitation, ElicitationAnswer, Permission, PermissionAnswer, Update};

use super::{
    decide,
    reports::{Report, Reports},
};
use crate::state::AgentState;

pub(super) struct Conversation {
    /// The session file, which takes one JSON line per message.
    file: Option<Mutex<File>>,
    reports: Reports,
    /// The agent's message in the running turn so far.
    message: Mutex<String>,
}

impl Conversation {
    /// The conversation written to `session_file`, which it reports with
    /// `reports`. One whose file cannot be opened is reported all the same.
    pub(super) fn new(session_file: &Path, reports: Reports) -> Self {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(session_file);
        let file = file
            .inspect_err(|error| {
                eprintln!("shoal: cannot write {}: {error}", session_file.display());
            })
            .ok();
        Self {
            file: file.map(Mutex::new),
            reports,
            message: Mutex::default(),
        }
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
    fn record(&self, method: &str, params: serde_json::Value) {
        let Some(file) = &self.file else {
            return;
        };
        let line = session_line(method, params, crate::time::UnixTime::now());
        let mut file = file.lock().unwrap_or_else(PoisonError::into_inner);
        if let Err(error) = writeln!(file, "{line}") {
            eprintln!("shoal: cannot write the session file: {error}");
        }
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

/// One line of the session file: a message of the conversation by its ACP
/// `method` and `params`, as the wrapper saw it `at`.
fn session_line(
    method: &str,
    params: serde_json::Value,
    at: crate::time::UnixTime,
) -> serde_json::Value {
    serde_json::json!({"at": at, "method": method, "params": params})
}

#[cfg(test)]
mod tests;
