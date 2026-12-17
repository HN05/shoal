use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use super::{AgentEnvironment, SessionFiles, Store};

/// The agents Shoal's execution wrapper serves over ACP, whose sessions'
/// files the wrapper writes.
pub(super) struct Acp;

impl Store for Acp {
    /// Shoal's own directory of them for the space the lookup is for.
    fn session_dir(&self, environment: &AgentEnvironment) -> Result<PathBuf> {
        let directory = (environment.acp_sessions).context(
            "Shoal looks for a session served over ACP only among the sessions of its space",
        )?;
        Ok(directory.to_owned())
    }

    /// The file `<id>.jsonl`.
    fn session_files(&self, directory: &Path, id: &str) -> std::io::Result<SessionFiles> {
        let file = PathBuf::from(format!("{id}.jsonl"));
        let files: Vec<_> = directory
            .join(&file)
            .is_file()
            .then_some(file)
            .into_iter()
            .collect();
        Ok(SessionFiles {
            transcript: files.first().cloned(),
            files,
        })
    }

    fn parser(&self) -> agent_sessions::Session {
        agent_sessions::Session::new(agent_sessions::Acp::default())
    }

    /// The wrapper's record of the conversation, while the agent keeps the
    /// session itself where it runs.
    fn holds_agent_state(&self) -> bool {
        false
    }
}
