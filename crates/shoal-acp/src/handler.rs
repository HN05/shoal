use std::sync::Arc;

use agent_client_protocol::v1::{
    ConnectionTo, Responder,
    schema::{
        ContentBlock, CreateElicitationRequest, CreateElicitationResponse, ElicitationAction,
        PermissionOptionKind, PlanEntryStatus, RequestPermissionOutcome, RequestPermissionRequest,
        RequestPermissionResponse, SelectedPermissionOutcome, SessionNotification, SessionUpdate,
    },
};
use futures_util::future::BoxFuture;

/// What the client hands its caller of what the agent sends.
pub trait Handler: Send + Sync + 'static {
    /// A message of the conversation as it goes over the wire, by its
    /// `method`: each prompt the client sends and the agent's answer to it,
    /// and each update, permission request and elicitation the agent sends.
    fn record(&self, method: &str, message: Message);

    fn update(&self, update: Update);

    /// The answer to a permission request. The agent's turn waits for it,
    /// while the client goes on serving the agent.
    fn permission(&self, request: Permission) -> BoxFuture<'static, PermissionAnswer>;

    /// The answer to a request for the user's input, which the agent's turn
    /// waits for as for a permission.
    fn elicitation(&self, request: Elicitation) -> BoxFuture<'static, ElicitationAnswer>;
}

/// A message of the conversation, as JSON-RPC holds it.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// A request's or a notification's parameters.
    Params(serde_json::Value),
    /// The result a request was answered with.
    Result(serde_json::Value),
    /// The error a request was answered with.
    Error(serde_json::Value),
}

/// What a `session/update` says that the caller reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    /// The agent's plan for its turn, whole.
    Plan(Vec<PlanStep>),
    /// Text that continues the agent's message.
    AgentMessage(String),
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanStep {
    pub content: String,
    pub status: StepStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    Pending,
    InProgress,
    Completed,
}

/// A request to run a tool call, which the client answers with one of its
/// options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permission {
    /// The tool call's title, as the agent gives it.
    pub title: Option<String>,
    pub options: Vec<PermissionOption>,
}

impl Permission {
    /// The first option of `kind`.
    pub fn option(&self, kind: PermissionKind) -> Option<&str> {
        (self.options.iter())
            .find(|option| option.kind == Some(kind))
            .map(|option| option.id.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionOption {
    pub id: String,
    /// What choosing it does, or `None` for a kind this client does not
    /// know.
    pub kind: Option<PermissionKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionKind {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionAnswer {
    /// The option with this ID.
    Selected(String),
    /// No answer, as when the turn is cancelled.
    Cancelled,
}

/// A request for the user's input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elicitation {
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElicitationAnswer {
    Decline,
    Cancel,
}

/// Record `notification` with `handler` and hand it its update.
pub(crate) fn notified(handler: &dyn Handler, notification: SessionNotification) {
    record(handler, "session/update", &notification);
    handler.update(update(notification.update));
}

/// Record `request` with `handler` and answer it, once `handler` does,
/// apart from the connection's dispatch, which goes on meanwhile.
pub(crate) fn ask_permission(
    handler: Arc<dyn Handler>,
    request: RequestPermissionRequest,
    responder: Responder<RequestPermissionResponse>,
    connection: &ConnectionTo<agent_client_protocol::Agent>,
) -> Result<(), agent_client_protocol::Error> {
    record(&*handler, "session/request_permission", &request);
    let asked = handler.permission(permission(request));
    connection.spawn(async move {
        let outcome = match asked.await {
            PermissionAnswer::Selected(id) => {
                RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(id))
            }
            PermissionAnswer::Cancelled => RequestPermissionOutcome::Cancelled,
        };
        responder.respond(RequestPermissionResponse::new(outcome))
    })
}

/// Record `request` with `handler` and answer it, as [`ask_permission`]
/// answers a permission request.
pub(crate) fn elicit(
    handler: Arc<dyn Handler>,
    request: CreateElicitationRequest,
    responder: Responder<CreateElicitationResponse>,
    connection: &ConnectionTo<agent_client_protocol::Agent>,
) -> Result<(), agent_client_protocol::Error> {
    record(&*handler, "elicitation/create", &request);
    let asked = handler.elicitation(Elicitation {
        message: request.message,
    });
    connection.spawn(async move {
        let action = match asked.await {
            ElicitationAnswer::Decline => ElicitationAction::Decline,
            ElicitationAnswer::Cancel => ElicitationAction::Cancel,
        };
        responder.respond(CreateElicitationResponse::new(action))
    })
}

/// Hand `handler` the message `method` with `params`. Each message this
/// client sends or reads serializes.
pub(crate) fn record(handler: &dyn Handler, method: &str, params: &impl serde::Serialize) {
    if let Ok(params) = serde_json::to_value(params) {
        handler.record(method, Message::Params(params));
    }
}

fn update(update: SessionUpdate) -> Update {
    match update {
        SessionUpdate::Plan(plan) => Update::Plan(
            (plan.entries.into_iter())
                .map(|entry| PlanStep {
                    content: entry.content,
                    status: match entry.status {
                        PlanEntryStatus::Pending => StepStatus::Pending,
                        PlanEntryStatus::InProgress => StepStatus::InProgress,
                        PlanEntryStatus::Completed => StepStatus::Completed,
                        _ => StepStatus::Pending,
                    },
                })
                .collect(),
        ),
        SessionUpdate::AgentMessageChunk(chunk) => match chunk.content {
            ContentBlock::Text(text) => Update::AgentMessage(text.text),
            _ => Update::Other,
        },
        _ => Update::Other,
    }
}

fn permission(request: RequestPermissionRequest) -> Permission {
    Permission {
        title: request.tool_call.fields.title,
        options: (request.options.into_iter())
            .map(|option| PermissionOption {
                id: option.option_id.to_string(),
                kind: match option.kind {
                    PermissionOptionKind::AllowOnce => Some(PermissionKind::AllowOnce),
                    PermissionOptionKind::AllowAlways => Some(PermissionKind::AllowAlways),
                    PermissionOptionKind::RejectOnce => Some(PermissionKind::RejectOnce),
                    PermissionOptionKind::RejectAlways => Some(PermissionKind::RejectAlways),
                    _ => None,
                },
            })
            .collect(),
    }
}
