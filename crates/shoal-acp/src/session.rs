use std::{path::PathBuf, sync::Arc};

use agent_client_protocol::{
    schema::ProtocolVersion,
    v1::{
        ConnectionTo,
        schema::{
            CancelNotification, ClientCapabilities, ContentBlock, EnvVariable, InitializeRequest,
            InitializeResponse, McpServerStdio, NewSessionRequest, PromptRequest, PromptResponse,
            SessionId, StopReason as AcpStopReason, SystemPrompt, TextContent,
        },
    },
};

use crate::handler::{Handler, Message, record};

const PROMPT: &str = "session/prompt";

/// The agent at the other end of a connection, before its session starts.
pub struct Agent {
    connection: ConnectionTo<agent_client_protocol::Agent>,
    handler: Arc<dyn Handler>,
}

/// What a session starts with.
#[derive(Debug, Clone, Default)]
pub struct Setup {
    /// The directory the agent works in.
    pub cwd: PathBuf,
    /// Other directories it works in, which an agent gets only where it
    /// advertises them.
    pub additional_directories: Vec<PathBuf>,
    pub mcp_servers: Vec<McpServer>,
    /// Instructions the agent adds to its own, which it gets only where it
    /// advertises a system prompt from the client.
    pub instructions: String,
}

/// An MCP server the agent starts on its standard streams, which every
/// agent supports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    pub command: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// A started session, and whether its agent took the instructions as its
/// system prompt.
pub struct Started {
    pub session: Session,
    pub took_instructions: bool,
}

/// An agent's session, which takes prompts one turn at a time.
#[derive(Clone)]
pub struct Session {
    connection: ConnectionTo<agent_client_protocol::Agent>,
    handler: Arc<dyn Handler>,
    id: SessionId,
}

/// Why a turn ended that the agent answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
}

/// A turn the agent did not answer with a stop reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnError {
    /// The agent answered the prompt with a JSON-RPC error.
    Agent {
        code: i32,
        message: String,
        data: Option<serde_json::Value>,
    },
    /// The connection ended before the agent answered.
    Disconnected(String),
}

impl std::fmt::Display for TurnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Agent { code, message, .. } => write!(f, "{message} (error {code})"),
            Self::Disconnected(error) => write!(f, "the agent disconnected: {error}"),
        }
    }
}

impl std::error::Error for TurnError {}

impl Agent {
    pub(crate) fn new(
        connection: ConnectionTo<agent_client_protocol::Agent>,
        handler: Arc<dyn Handler>,
    ) -> Self {
        Self {
            connection,
            handler,
        }
    }

    /// Initialize the connection and start a session with `setup`.
    pub async fn start(self, setup: Setup) -> anyhow::Result<Started> {
        let initialized = self.initialize().await?;
        let capabilities = &initialized.agent_capabilities.session_capabilities;
        let took_instructions =
            capabilities.system_prompt.is_some() && !setup.instructions.is_empty();
        let mut request = NewSessionRequest::new(setup.cwd)
            .mcp_servers(setup.mcp_servers.into_iter().map(stdio_server).collect());
        if capabilities.additional_directories.is_some() {
            request = request.additional_directories(setup.additional_directories);
        }
        if took_instructions {
            request = request.system_prompt(SystemPrompt::new(vec![text(setup.instructions)]));
        }
        let created = (self.connection.send_request(request).block_task().await)
            .map_err(|error| anyhow::anyhow!("the agent started no session: {error}"))?;
        Ok(Started {
            session: Session {
                connection: self.connection,
                handler: self.handler,
                id: created.session_id,
            },
            took_instructions,
        })
    }

    /// Initialize the connection as a client that offers the agent neither
    /// its file system nor its terminals, refusing an agent that does not
    /// speak protocol v1.
    async fn initialize(&self) -> anyhow::Result<InitializeResponse> {
        let request = InitializeRequest::new(ProtocolVersion::V1)
            .client_capabilities(ClientCapabilities::new());
        let initialized = (self.connection.send_request(request).block_task().await)
            .map_err(|error| anyhow::anyhow!("the agent did not initialize: {error}"))?;
        anyhow::ensure!(
            initialized.protocol_version == ProtocolVersion::V1,
            "the agent speaks ACP {}, not 1",
            initialized.protocol_version
        );
        Ok(initialized)
    }
}

impl Session {
    pub fn id(&self) -> &str {
        &self.id.0
    }

    /// Send `prompt` and wait for the turn it starts to end.
    pub async fn prompt(&self, prompt: String) -> Result<StopReason, TurnError> {
        let request = PromptRequest::new(self.id.clone(), vec![text(prompt)]);
        record(&*self.handler, PROMPT, &request);
        let answer = self.connection.send_request(request).block_task().await;
        self.record_answer(&answer);
        match answer {
            Ok(response) => Ok(stop_reason(response.stop_reason)),
            Err(error) if disconnected(&error) => Err(TurnError::Disconnected(error.to_string())),
            Err(error) => Err(TurnError::Agent {
                code: error.code.into(),
                message: error.message,
                data: error.data,
            }),
        }
    }

    /// Hand the handler the agent's `answer` to a prompt, which a
    /// connection that ended never gave.
    fn record_answer(&self, answer: &Result<PromptResponse, agent_client_protocol::Error>) {
        let message = match answer {
            Ok(response) => serde_json::to_value(response).map(Message::Result),
            Err(error) if agent_client_protocol::is_connection_terminated(error) => return,
            Err(error) => serde_json::to_value(error).map(Message::Error),
        };
        if let Ok(message) = message {
            self.handler.record(PROMPT, message);
        }
    }

    /// Ask the agent to end its running turn, which it then ends as
    /// cancelled.
    pub fn cancel(&self) -> anyhow::Result<()> {
        (self.connection)
            .send_notification(CancelNotification::new(self.id.clone()))
            .map_err(|error| anyhow::anyhow!("cannot cancel the agent's turn: {error}"))
    }
}

/// Whether `error` is the connection's end rather than the agent's answer:
/// the connection ended, or the agent's output closed, as when it exits.
fn disconnected(error: &agent_client_protocol::Error) -> bool {
    agent_client_protocol::is_connection_terminated(error)
        || agent_client_protocol::is_incoming_transport_closed(error)
}

fn text(text: String) -> ContentBlock {
    ContentBlock::Text(TextContent::new(text))
}

fn stdio_server(server: McpServer) -> agent_client_protocol::v1::schema::McpServer {
    let env = (server.env.into_iter())
        .map(|(name, value)| EnvVariable::new(name, value))
        .collect();
    let stdio = McpServerStdio::new(server.name, server.command)
        .args(server.args)
        .env(env);
    agent_client_protocol::v1::schema::McpServer::Stdio(stdio)
}

/// A stop reason a later protocol adds ends the turn as `end_turn` does.
fn stop_reason(reason: AcpStopReason) -> StopReason {
    match reason {
        AcpStopReason::MaxTokens => StopReason::MaxTokens,
        AcpStopReason::MaxTurnRequests => StopReason::MaxTurnRequests,
        AcpStopReason::Refusal => StopReason::Refusal,
        AcpStopReason::Cancelled => StopReason::Cancelled,
        _ => StopReason::EndTurn,
    }
}
