use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use shoal_core::agents::acp::McpServer;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_protocol::agent::ModelChoice;

use crate::launch::SessionOrigin;

/// The launch hands it in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Opening {
    /// In a file the session's ID names.
    pub(crate) sessions: PathBuf,
    pub(crate) directories: Vec<PathBuf>,
    pub(crate) mcp_servers: Vec<McpServer>,
    pub(crate) instructions: String,
    pub(crate) prompt: Option<String>,
    pub(crate) origin: SessionOrigin,
    pub(crate) model: ModelChoice,
}

impl Opening {
    pub(crate) fn write(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_vec(self)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create {}", parent.display()))?;
        }
        std::fs::write(path, json).with_context(|| format!("write {}", path.display()))
    }

    /// The file goes once read: the wrapper keeps what it needs.
    pub(crate) fn take(path: &Path) -> Result<Self> {
        let json = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let opening = serde_json::from_slice(&json)
            .with_context(|| format!("read the ACP session's opening {}", path.display()))?;
        if let Err(error) = std::fs::remove_file(path) {
            eprintln!("warning: cannot remove {}: {error}", path.display());
        }
        Ok(opening)
    }

    pub(super) fn setup(&self, directory: &Path) -> shoal_acp::Setup {
        shoal_acp::Setup {
            cwd: directory.to_owned(),
            additional_directories: self.directories.clone(),
            mcp_servers: (self.mcp_servers.iter())
                .map(|server| shoal_acp::McpServer {
                    name: server.name.clone(),
                    command: server.command.clone(),
                    args: server.args.clone(),
                    env: server.env.clone().into_iter().collect(),
                })
                .collect(),
            instructions: self.instructions.clone(),
            origin: match &self.origin {
                SessionOrigin::New => shoal_acp::Origin::New,
                SessionOrigin::Resume(id) => shoal_acp::Origin::Resume(id.to_string()),
                SessionOrigin::Fork(id) => shoal_acp::Origin::Fork(id.to_string()),
            },
        }
    }

    pub(super) fn session_file(&self, session: &AgentSessionId) -> PathBuf {
        super::session_file::path(&self.sessions, session.as_str())
    }
}
