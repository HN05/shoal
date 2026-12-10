//! The sessions of a space whose files this machine has, and what their
//! records copy in.
use std::{collections::BTreeMap, path::PathBuf};

use anyhow::Result;
use shoal_ids::{execution_ids::ExecutionId, member_ids::MemberId};
use shoal_protocol::{
    env::Environment,
    transcripts::{self, Environments, Found, ReportedSession, SpaceSessions},
};

use crate::{files::SessionFiles, record::Tool, source::Source};

/// A session of a space, with where its tool keeps its files.
pub(crate) struct Located {
    pub reported: ReportedSession,
    pub execution: ExecutionId,
    pub tool: Tool,
    pub found: Found,
    /// The file its main agent writes.
    pub main: PathBuf,
    /// How long each of its files that makes events was when it was found.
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
/// agents Shoal launched, whose tool's files Shoal parses, looked for under
/// `home` and where `inherited` and the agents' environments say.
pub(crate) fn locate(
    (home, inherited): (&std::path::Path, &Environment),
    sessions: &SpaceSessions,
) -> Result<Vec<Located>> {
    let environments = Environments::new(home, &sessions.environments, inherited);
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
        let Some(found) = transcripts::find(store, &environments, reported.session.as_str())?
        else {
            continue;
        };
        let Some(main) = found.files.transcript.clone() else {
            continue;
        };
        located.push(Located {
            reported: reported.clone(),
            execution,
            tool: Tool {
                name: integration.to_string(),
                version: None,
            },
            sizes: sizes(&found, &store.parser())?,
            found,
            main,
            store,
        });
    }
    Ok(located)
}

/// How long each file of `found` that makes events, as `parser` reads
/// them, is now.
fn sizes(found: &Found, parser: &agent_sessions::Session) -> Result<BTreeMap<PathBuf, u64>> {
    let mut sizes = BTreeMap::new();
    for (path, file) in found.paths() {
        if !parser.makes_events(&file) {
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
    /// `source`, after an earlier one that recorded them to where
    /// `recorded` says.
    pub fn into_reading(self, source: Source, recorded: BTreeMap<PathBuf, u64>) -> SessionFiles {
        SessionFiles::new((self.store, self.found, self.main), source, recorded)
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
