use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
};

use anyhow::Result;
use shoal_daemon_base::log;
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, member_ids::MemberId,
};
use shoal_protocol::transcripts::{self, Environments, Found, ReportedSession, SpaceSessions};

use crate::{files::SessionFiles, positions::Recorded, record::Tool, source::Source};

pub(crate) struct Located {
    pub reported: ReportedSession,
    pub execution: ExecutionId,
    pub tool: Tool,
    pub found: Found,
    pub main: PathBuf,
    pub recorded: BTreeMap<PathBuf, Recorded>,
    pub sizes: BTreeMap<PathBuf, u64>,
    store: &'static dyn transcripts::Store,
}

pub(crate) struct Copied {
    pub machine: Option<MemberId>,
    pub mode: String,
    pub origin: Option<String>,
}

/// A session whose files cannot be looked for is left
/// out, so the space's other sessions are still read.
pub(crate) fn locate(
    environments: &Environments,
    sessions: &SpaceSessions,
    mut recorded: HashMap<AgentSessionId, BTreeMap<PathBuf, Recorded>>,
) -> Result<Vec<Located>> {
    let environments = environments.each();
    let mut located = Vec::new();
    for reported in &sessions.sessions {
        let Some(integration) = sessions.integrations.get(&reported.agent).copied() else {
            continue;
        };
        let (Some(execution), Some(store)) =
            (reported.execution.clone(), transcripts::store(integration))
        else {
            continue;
        };
        let found = match transcripts::find(store, &environments, reported.session.as_str()) {
            Ok(Some(found)) => found,
            Ok(None) => continue,
            Err(error) => {
                log!(
                    "usage: session {} not looked for: {error:#}",
                    reported.session
                );
                continue;
            }
        };
        let Some(main) = found.files.transcript.clone() else {
            continue;
        };
        let recorded = recorded.remove(&reported.session).unwrap_or_default();
        located.push(Located {
            reported: reported.clone(),
            execution,
            tool: Tool {
                name: integration.to_string(),
                version: None,
            },
            sizes: sizes(&found, &store.parser(), &recorded)?,
            recorded,
            found,
            main,
            store,
        });
    }
    Ok(located)
}

/// Includes each file `recorded` names, such as a subagent's own rollout
/// that no listing holds.
fn sizes(
    found: &Found,
    parser: &agent_sessions::Session,
    recorded: &BTreeMap<PathBuf, Recorded>,
) -> Result<BTreeMap<PathBuf, u64>> {
    let mut sizes = BTreeMap::new();
    let recorded = (recorded.keys()).map(|file| (found.directory.join(file), file.clone()));
    for (path, file) in found.paths().chain(recorded) {
        if !parser.makes_events(&file) || sizes.contains_key(&file) {
            continue;
        }
        match std::fs::metadata(&path) {
            Ok(metadata) => sizes.insert(file, metadata.len()),
            // A file its tool replaced may come back.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
    }
    Ok(sizes)
}

impl Located {
    pub fn into_reading(self, source: Source) -> SessionFiles {
        SessionFiles::new((self.store, self.found, self.main), source, self.recorded)
    }

    pub fn source(
        &self,
        copied: &Copied,
        account: Option<shoal_protocol::usage::Account>,
    ) -> Source {
        Source {
            machine: copied.machine.clone(),
            execution: self.execution.clone(),
            session: self.reported.session.clone(),
            tool: self.tool.clone(),
            mode: copied.mode.clone(),
            origin: copied.origin.clone(),
            account,
        }
    }
}
