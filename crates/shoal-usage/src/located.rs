//! The sessions of a space whose files this machine has, and what their
//! records copy in.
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

/// A session of a space, with where its tool keeps its files.
pub(crate) struct Located {
    pub reported: ReportedSession,
    pub execution: ExecutionId,
    pub tool: Tool,
    pub found: Found,
    /// The file its main agent writes.
    pub main: PathBuf,
    /// What earlier readings recorded of each of its files.
    pub recorded: BTreeMap<PathBuf, Recorded>,
    /// How long each of its files that makes events was when it was found,
    /// those earlier readings recorded included.
    pub sizes: BTreeMap<PathBuf, u64>,
    store: &'static dyn transcripts::Store,
}

/// What every record of a space's reading copies in.
pub(crate) struct Copied {
    pub machine: Option<MemberId>,
    pub mode: String,
    pub origin: Option<String>,
}

/// The sessions of `sessions` whose files this machine has: those of
/// agents Shoal launched, whose tool's files Shoal parses, looked for where
/// `environments` say. Earlier readings recorded each session's files as
/// `recorded` says. A session whose files cannot be looked for is left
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

/// How long each file of `found` that makes events, as `parser` reads
/// them, is now, with each file `recorded` names, such as a subagent's own
/// rollout that no listing holds.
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
    /// A reading of its files from their start, whose records hold
    /// `source`, after the earlier readings.
    pub fn into_reading(self, source: Source) -> SessionFiles {
        SessionFiles::new((self.store, self.found, self.main), source, self.recorded)
    }

    /// What each of its records holds beside its response.
    pub fn source(&self, copied: &Copied) -> Source {
        Source {
            machine: copied.machine.clone(),
            execution: self.execution.clone(),
            session: self.reported.session.clone(),
            tool: self.tool.clone(),
            mode: copied.mode.clone(),
            origin: copied.origin.clone(),
            account: None,
        }
    }
}
