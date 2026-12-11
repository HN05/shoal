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

pub trait Handler: Send + Sync + 'static {
    fn record(&self, method: &str, message: Message);

    fn update(&self, update: Update);

    fn permission(&self, request: Permission) -> BoxFuture<'static, PermissionAnswer>;

    fn elicitation(&self, request: Elicitation) -> BoxFuture<'static, ElicitationAnswer>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Params(serde_json::Value),
    Result(serde_json::Value),
    Error(serde_json::Value),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    Plan(Vec<PlanStep>),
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permission {
    pub title: Option<String>,
    pub options: Vec<PermissionOption>,
}

impl Permission {
    pub fn option(&self, kind: PermissionKind) -> Option<&str> {
        (self.options.iter())
            .find(|option| option.kind == Some(kind))
            .map(|option| option.id.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionOption {
    pub id: String,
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
    Selected(String),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elicitation {
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElicitationAnswer {
    Decline,
    Cancel,
}

pub(crate) fn notified(handler: &dyn Handler, notification: SessionNotification) {
    record(handler, "session/update", &notification);
    handler.update(update(notification.update));
}

pub(crate) fn ask_permission(
    handler: Arc<dyn Handler>,
    request: RequestPermissionRequest,
    responder: Responder<RequestPermissionResponse>,
    connection: &ConnectionTo<agent_client_protocol::Agent>,
) -> Result<(), agent_client_protocol::Error> {
    record(&*handler, "session/request_permission", &request);
    let asked = handler.permission(permission(request));
    // The agent's turn waits for the answer while the connection goes on
    // serving it.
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
