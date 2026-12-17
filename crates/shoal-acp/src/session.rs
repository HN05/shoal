use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use agent_client_protocol::{
    schema::ProtocolVersion,
    v1::{
        ConnectionTo,
        schema::{
            CancelNotification, ClientCapabilities, ContentBlock, ElicitationCapabilities,
            ElicitationFormCapabilities, EnvVariable, ForkSessionRequest, InitializeRequest,
            InitializeResponse, LoadSessionRequest, McpServerStdio, NewSessionRequest,
            PromptRequest, PromptResponse, ResumeSessionRequest, SessionConfigOption, SessionId,
            SetSessionConfigOptionRequest, StopReason as AcpStopReason, SystemPrompt, TextContent,
        },
    },
};

use crate::{
    Advertised,
    handler::{Handler, Message, record},
    options::{self, ConfigOption},
};

/// `$new` with the session ID `$id`, if any, and `$fields`: the request
/// that starts one kind of session, whose builders share their names.
macro_rules! session_request {
    ($new:path, $fields:expr $(, $id:expr)?) => {{
        let Fields {
            cwd,
            additional_directories,
            mcp_servers,
            system_prompt,
        } = $fields;
        let request = $new($($id.to_owned(),)? cwd).mcp_servers(mcp_servers);
        let request = match additional_directories {
            Some(directories) => request.additional_directories(directories),
            None => request,
        };
        request.system_prompt(system_prompt)
    }};
}

const PROMPT: &str = "session/prompt";
const INITIALIZE: &str = "initialize";

pub struct Agent {
    connection: ConnectionTo<agent_client_protocol::Agent>,
    handler: Arc<dyn Handler>,
    /// Whether the agent replays a session's history, whose updates the
    /// handler does not hear.
    replaying: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Default)]
pub struct Setup {
    pub cwd: PathBuf,
    pub additional_directories: Vec<PathBuf>,
    pub mcp_servers: Vec<McpServer>,
    pub instructions: String,
    pub origin: Origin,
}

/// The session a client starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Origin {
    #[default]
    New,
    /// The session of this ID, which continues.
    Resume(String),
    /// A new session from the history of the session of this ID.
    Fork(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    pub command: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

pub struct Started {
    pub session: Session,
    pub took_instructions: bool,
    pub began: Began,
    /// The session's options that take one of several values.
    pub options: Vec<ConfigOption>,
}

/// How a session began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Began {
    /// A new session, also for an agent asked to resume one that it did
    /// not resume or load.
    New,
    Resumed,
    Forked,
}

/// The session an agent opened, with its options.
struct Opened {
    id: SessionId,
    options: Option<Vec<SessionConfigOption>>,
    began: Began,
}

impl Opened {
    fn new(id: SessionId, options: Option<Vec<SessionConfigOption>>, began: Began) -> Self {
        Self { id, options, began }
    }

    fn continued(id: &str, options: Option<Vec<SessionConfigOption>>, began: Began) -> Self {
        Self::new(SessionId::new(id), options, began)
    }
}

#[derive(Clone)]
pub struct Session {
    connection: ConnectionTo<agent_client_protocol::Agent>,
    handler: Arc<dyn Handler>,
    id: SessionId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnError {
    Agent {
        code: i32,
        message: String,
        data: Option<serde_json::Value>,
    },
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
        replaying: Arc<AtomicBool>,
    ) -> Self {
        Self {
            connection,
            handler,
            replaying,
        }
    }

    /// Start the session `setup.origin` asks for: a new one, one the agent
    /// resumes or loads, else a new one, or a fork, which an agent that
    /// does not advertise forking refuses.
    pub async fn start(self, setup: Setup) -> anyhow::Result<Started> {
        let initialized = self.initialize().await?;
        let advertised = Advertised::of(&initialized.agent_capabilities);
        let opened = match &setup.origin {
            Origin::Resume(id) => match self.continue_session(&setup, &advertised, id).await {
                Some(continued) => continued,
                None => self.open_new(&setup, &advertised).await?,
            },
            Origin::Fork(id) => {
                anyhow::ensure!(advertised.fork, "the agent does not fork sessions");
                let request =
                    session_request!(ForkSessionRequest::new, fields(&setup, &advertised), id);
                let forked = self.send(request, "forked").await?;
                Opened::new(forked.session_id, forked.config_options, Began::Forked)
            }
            Origin::New => self.open_new(&setup, &advertised).await?,
        };
        Ok(Started {
            session: Session {
                connection: self.connection,
                handler: self.handler,
                id: opened.id,
            },
            took_instructions: advertised.system_prompt && !setup.instructions.is_empty(),
            began: opened.began,
            options: options::select_options(opened.options),
        })
    }

    /// Session `id` continued, as the agent resumes or loads it. None where
    /// it does neither, or answers with an error, as for a session whose
    /// state it does not have on this machine.
    async fn continue_session(
        &self,
        setup: &Setup,
        advertised: &Advertised,
        id: &str,
    ) -> Option<Opened> {
        if advertised.resume {
            let request =
                session_request!(ResumeSessionRequest::new, fields(setup, advertised), id);
            let resumed = unresumed(self.send(request, "resumed").await)?;
            return Some(Opened::continued(
                id,
                resumed.config_options,
                Began::Resumed,
            ));
        }
        if !advertised.load {
            return None;
        }
        let request = session_request!(LoadSessionRequest::new, fields(setup, advertised), id);
        // The agent replays the session's history, which the client already
        // holds, before it answers.
        self.replaying.store(true, Ordering::SeqCst);
        let loaded = self.send(request, "loaded").await;
        self.replaying.store(false, Ordering::SeqCst);
        Some(Opened::continued(
            id,
            unresumed(loaded)?.config_options,
            Began::Resumed,
        ))
    }

    async fn open_new(&self, setup: &Setup, advertised: &Advertised) -> anyhow::Result<Opened> {
        let request = session_request!(NewSessionRequest::new, fields(setup, advertised));
        let created = self.send(request, "started").await?;
        Ok(Opened::new(
            created.session_id,
            created.config_options,
            Began::New,
        ))
    }

    /// Send `request`, which starts a session, refusing an error the
    /// agent answers with.
    async fn send<R>(&self, request: R, started: &str) -> anyhow::Result<R::Response>
    where
        R: agent_client_protocol::JsonRpcRequest,
    {
        (self.connection.send_request(request).block_task().await)
            .map_err(|error| anyhow::anyhow!("the agent {started} no session: {error}"))
    }

    async fn initialize(&self) -> anyhow::Result<InitializeResponse> {
        let elicitation = ElicitationCapabilities::new().form(ElicitationFormCapabilities::new());
        let request = InitializeRequest::new(ProtocolVersion::V1)
            .client_capabilities(ClientCapabilities::new().elicitation(elicitation));
        let initialized = (self.connection.send_request(request).block_task().await)
            .map_err(|error| anyhow::anyhow!("the agent did not initialize: {error}"))?;
        if let Ok(answer) = serde_json::to_value(&initialized) {
            self.handler.record(INITIALIZE, Message::Result(answer));
        }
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

    /// Set the session's option `id` to the value `value` names.
    /// Returns the session's options after the change, since another model
    /// can offer other efforts.
    pub async fn set_option(&self, id: &str, value: &str) -> anyhow::Result<Vec<ConfigOption>> {
        let request = SetSessionConfigOptionRequest::new(self.id.clone(), id.to_owned(), value);
        (self.connection.send_request(request).block_task().await)
            .map(|answer| options::select_options(Some(answer.config_options)))
            .map_err(|error| anyhow::anyhow!("the agent did not set {id} to {value}: {error}"))
    }

    pub fn cancel(&self) -> anyhow::Result<()> {
        (self.connection)
            .send_notification(CancelNotification::new(self.id.clone()))
            .map_err(|error| anyhow::anyhow!("cannot cancel the agent's turn: {error}"))
    }
}

/// What every request that starts a session takes, as the agent
/// advertises it takes them.
struct Fields {
    cwd: PathBuf,
    additional_directories: Option<Vec<PathBuf>>,
    mcp_servers: Vec<agent_client_protocol::v1::schema::McpServer>,
    system_prompt: Option<SystemPrompt>,
}

/// The answer to a resume or load, else none, writing the agent's error to
/// the wrapper's log, since the new session that replaces it hides it.
fn unresumed<T>(answer: anyhow::Result<T>) -> Option<T> {
    answer
        .inspect_err(|error| eprintln!("warning: {error:#}; starting a new session instead"))
        .ok()
}

fn fields(setup: &Setup, advertised: &Advertised) -> Fields {
    let instructions = &setup.instructions;
    Fields {
        cwd: setup.cwd.clone(),
        additional_directories: (advertised.additional_directories)
            .then(|| setup.additional_directories.clone()),
        mcp_servers: (setup.mcp_servers.iter().cloned())
            .map(stdio_server)
            .collect(),
        system_prompt: (advertised.system_prompt && !instructions.is_empty())
            .then(|| SystemPrompt::new(vec![text(instructions.clone())])),
    }
}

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

fn stop_reason(reason: AcpStopReason) -> StopReason {
    match reason {
        AcpStopReason::MaxTokens => StopReason::MaxTokens,
        AcpStopReason::MaxTurnRequests => StopReason::MaxTurnRequests,
        AcpStopReason::Refusal => StopReason::Refusal,
        AcpStopReason::Cancelled => StopReason::Cancelled,
        _ => StopReason::EndTurn,
    }
}
