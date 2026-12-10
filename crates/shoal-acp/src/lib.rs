//! The client side of the Agent Client Protocol (ACP) v1, built on its
//! official SDK. It starts a session with an agent over the agent's standard
//! streams, prompts it and cancels its turns, and hands what the agent sends
//! to its caller. It knows nothing of Shoal.
mod handler;
mod session;

use std::sync::Arc;

use agent_client_protocol::{ByteStreams, Client, on_receive_notification, on_receive_request};
use futures_util::io::{AsyncRead, AsyncWrite};

pub use handler::{
    Elicitation, ElicitationAnswer, Handler, Message, Permission, PermissionAnswer, PermissionKind,
    PermissionOption, PlanStep, StepStatus, Update,
};
pub use session::{Agent, McpServer, Session, Setup, Started, StopReason, TurnError};

/// Serve the agent whose standard input is `to_agent` and whose standard
/// output is `from_agent`, handing what it sends to `handler`, while
/// `client` drives it. Ends with what `client` returns, once it returns,
/// or fails once the connection does.
pub async fn connect<T>(
    (to_agent, from_agent): (
        impl AsyncWrite + Send + 'static,
        impl AsyncRead + Send + 'static,
    ),
    handler: Arc<dyn Handler>,
    client: impl AsyncFnOnce(Agent) -> T,
) -> anyhow::Result<T> {
    let updates = handler.clone();
    let permissions = handler.clone();
    let elicitations = handler.clone();
    let connected = Client
        .v1()
        .name("shoal")
        .on_receive_notification(
            async move |notification, _connection| {
                handler::notified(&*updates, notification);
                Ok(())
            },
            on_receive_notification!(),
        )
        .on_receive_request(
            async move |request, responder, connection| {
                handler::ask_permission(permissions.clone(), request, responder, &connection)
            },
            on_receive_request!(),
        )
        .on_receive_request(
            async move |request, responder, connection| {
                handler::elicit(elicitations.clone(), request, responder, &connection)
            },
            on_receive_request!(),
        )
        .connect_with(
            ByteStreams::new(to_agent, from_agent),
            async move |connection| Ok(client(Agent::new(connection, handler)).await),
        )
        .await;
    connected.map_err(|error| anyhow::anyhow!("the agent's connection failed: {error}"))
}

#[cfg(test)]
mod tests;
