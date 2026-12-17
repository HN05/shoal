use std::{collections::BTreeMap, ffi::OsStr, path::PathBuf};

use serde::{Deserialize, Serialize};

use super::{Integration, Launch, LeadingWords, Wake};
use crate::{config::Effective, fsutil::executables::find_executable};

/// Every tool whose transport is the Agent Client Protocol, which runs
/// detached with the execution wrapper as its client.
pub(super) struct Acp;

impl Integration for Acp {
    fn launch(&self) -> Launch<'_> {
        Launch::Acp
    }

    fn wakes(&self) -> Wake {
        Wake::Prompt
    }

    fn leading_words(&self) -> LeadingWords {
        LeadingWords::Unread
    }
}

/// An MCP server an ACP agent starts on its standard streams.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServer {
    pub name: String,
    pub command: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

/// The MCP servers `settings` turn on, each program by its path on
/// `search_path` where it is there, since ACP names a server's program by
/// its absolute path.
pub fn mcp_servers(settings: &Effective, search_path: &OsStr) -> Vec<McpServer> {
    (settings.mcp.enabled())
        .map(|(name, server)| McpServer {
            name: name.to_owned(),
            command: find_executable(OsStr::new(&server.command), search_path)
                .unwrap_or_else(|| server.command.clone().into()),
            args: server.args.clone(),
            env: server.env.clone(),
        })
        .collect()
}
