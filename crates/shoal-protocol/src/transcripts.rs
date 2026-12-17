mod acp;
mod claude;
mod codex;
pub mod events;

use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    path::{Component, Path, PathBuf},
};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{base64_bytes::Base64, env::Environment, integrations::IntegrationKind, paths::Paths};
use shoal_ids::agent_session_ids::AgentSessionId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionFile {
    pub agent: crate::agent::Agent,
    pub session: AgentSessionId,
    pub path: PathBuf,
    pub size: u64,
}

impl SessionFile {
    /// Whether its path stays in the directory the agent keeps its
    /// sessions in: relative, with nothing but names, so a file another
    /// machine carries is never written elsewhere.
    pub fn stays_in_session_directory(&self) -> bool {
        let mut components = self.path.components().peekable();
        components.peek().is_some()
            && components.all(|component| matches!(component, Component::Normal(_)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CarriedSessionFile {
    pub file: SessionFile,
    pub contents: PathBuf,
}

/// A session an agent of a space reported. Sessions its hooks never
/// reported, such as those before a `/clear`, stay unknown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReportedSession {
    pub agent: crate::agent::Agent,
    pub session: AgentSessionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<ExecutionId>,
    pub current: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continued_from: Option<HandedOverSession>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HandedOverSession {
    pub agent: crate::agent::Agent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<AgentSessionId>,
    pub integration: IntegrationKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceSessions {
    pub sessions: Vec<ReportedSession>,
    pub integrations: BTreeMap<crate::agent::Agent, IntegrationKind>,
    pub environments: Vec<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Transcript {
    #[serde(flatten)]
    pub session: ReportedSession,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub files: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The session a client follows, sent before its files' bytes. The space's
/// ID follows it again where its number may name another space by then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FollowedSession {
    #[serde(flatten)]
    pub session: ReportedSession,
    pub integration: IntegrationKind,
    pub space: shoal_ids::space_ids::SpaceId,
}

impl FollowedSession {
    pub fn parser(&self) -> Option<agent_sessions::Session> {
        store(self.integration).map(Store::parser)
    }
}

/// How far a client read a followed file, and how long the file was then,
/// which tells a file its tool wrote anew, shorter, once it follows again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReadTo {
    pub offset: u64,
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FollowStart {
    /// Where the client already read each file to. The follow sends each
    /// from there, or from 0 as a reset once the file got shorter.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub from: BTreeMap<PathBuf, ReadTo>,
    /// Each file `from` leaves out starts at a line start in its last
    /// `tail` bytes, or at the start of the line they lie in when they
    /// hold none. Without it, such a file comes whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail: Option<u64>,
}

/// Bytes of a followed session's file, as its tool wrote them from
/// `offset` on. A file that shrank, as one its tool wrote again, comes
/// again from offset 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionBytes {
    /// The file, relative to its tool's session directory; the
    /// transcript or another file of the session.
    pub file: PathBuf,
    pub offset: u64,
    pub size: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    pub data: Base64,
}

impl SessionBytes {
    pub fn new(file: PathBuf, offset: u64, size: u64, bytes: &[u8]) -> Self {
        Self {
            file,
            offset,
            size,
            reset: false,
            data: Base64::encode(bytes),
        }
    }

    pub fn bytes(&self) -> Result<Vec<u8>> {
        self.data.decode()
    }
}

/// The transcripts of `sessions`, which `space`'s agents reported.
pub fn locate(
    (paths, space): (&Paths, &SpaceId),
    sessions: &SpaceSessions,
    inherited: &Environment,
) -> Vec<Transcript> {
    let environments = Environments::of_space((paths, space), &sessions.environments, inherited);
    locate_in(&environments, sessions)
}

fn locate_in(environments: &Environments, sessions: &SpaceSessions) -> Vec<Transcript> {
    let environments = environments.each();
    sessions
        .sessions
        .iter()
        .map(|reported| {
            let integration = sessions.integrations.get(&reported.agent).copied();
            let store = store(integration.unwrap_or(IntegrationKind::None));
            transcript(reported.clone(), store, &environments)
        })
        .collect()
}

/// Whether this machine has the transcript of `agent`'s session `session`,
/// which `space`, whose `sessions` these are, reported: wherever
/// [`locate`] looks for it under `paths` from `inherited`, this process's
/// environment, or where the agent keeps its files with `configured`, the
/// environment it launches with now. `None` when
/// Shoal cannot tell: for an agent whose tool's files it cannot find, where
/// none of those places holds the tool's session directory, or when the
/// lookup fails.
pub fn has_transcript(
    (paths, space, inherited): (&Paths, &SpaceId, &Environment),
    sessions: &SpaceSessions,
    configured: &BTreeMap<String, OsString>,
    agent: &crate::agent::Agent,
    session: &AgentSessionId,
) -> Option<bool> {
    let environments = Environments::of_space((paths, space), &sessions.environments, inherited);
    let acp_sessions = paths.acp_sessions(space);
    let mut each = environments.each();
    each.push(AgentEnvironment {
        acp_sessions: Some(&acp_sessions),
        ..AgentEnvironment::new(&paths.home, configured, inherited)
    });
    has_transcript_in(&each, sessions, agent, session)
}

fn has_transcript_in(
    environments: &[AgentEnvironment],
    sessions: &SpaceSessions,
    agent: &crate::agent::Agent,
    session: &AgentSessionId,
) -> Option<bool> {
    let store = store(*sessions.integrations.get(agent)?)?;
    let kept = |environment| store.session_dir(environment).is_ok_and(|dir| dir.is_dir());
    if !environments.iter().any(kept) {
        return None;
    }
    let found = find(store, environments, session.as_str()).ok()?;
    Some(found.is_some_and(|found| found.files.transcript.is_some()))
}

fn transcript(
    session: ReportedSession,
    store: Option<&dyn Store>,
    environments: &[AgentEnvironment],
) -> Transcript {
    let found = store.map(|store| find(store, environments, session.session.as_str()));
    let (found, error) = match found.transpose() {
        Ok(found) => (found.flatten(), None),
        Err(error) => (None, Some(format!("{error:#}"))),
    };
    let (path, files) = found.map_or_else(Default::default, |found| {
        let directory = found.directory;
        let path = found.files.transcript.map(|path| directory.join(path));
        let files = found.files.files.iter().map(|file| directory.join(file));
        (path, files.collect())
    });
    Transcript {
        session,
        path,
        files,
        error,
    }
}

pub struct AgentEnvironment<'a> {
    pub home: &'a Path,
    pub configured: &'a BTreeMap<String, OsString>,
    pub inherited: &'a Environment,
    pub removed: &'a BTreeSet<String>,
    /// The directory of the files of the sessions Shoal's execution wrapper
    /// serves over ACP for the space a lookup is for; none where it names
    /// no space, which then finds no such session.
    pub acp_sessions: Option<&'a Path>,
}

impl<'a> AgentEnvironment<'a> {
    pub fn new(
        home: &'a Path,
        configured: &'a BTreeMap<String, OsString>,
        inherited: &'a Environment,
    ) -> Self {
        static NOTHING_REMOVED: BTreeSet<String> = BTreeSet::new();
        Self {
            home,
            configured,
            inherited,
            removed: &NOTHING_REMOVED,
            acp_sessions: None,
        }
    }

    /// `inherited`, the environment of the process that starts it, alone,
    /// which agents Shoal does not track, such as chats and desktop apps,
    /// run with.
    pub fn inherited(home: &'a Path, inherited: &'a Environment) -> Self {
        static NONE: BTreeMap<String, OsString> = BTreeMap::new();
        Self::new(home, &NONE, inherited)
    }

    pub fn variable(&self, name: &str) -> Option<OsString> {
        let configured = self.configured.get(name).cloned();
        let inherited = || {
            (!self.removed.contains(name))
                .then(|| self.inherited.var_os(name).map(ToOwned::to_owned))?
        };
        configured.or_else(inherited)
    }

    /// The [`AGENT_CONFIG_VARIABLES`](crate::env::AGENT_CONFIG_VARIABLES)
    /// it sets, configured or inherited, which the daemon keeps as where the
    /// agent keeps its config; a value that is not UTF-8 cannot be kept.
    pub fn config_variables(&self) -> BTreeMap<String, String> {
        crate::env::AGENT_CONFIG_VARIABLES
            .iter()
            .filter_map(|&name| {
                let value = self.variable(name)?.into_string().ok()?;
                Some((name.to_owned(), value))
            })
            .collect()
    }
}

/// Every environment a repository's agents may have run with: this
/// process's under a home directory, and each set of
/// [`AgentEnvironment::config_variables`] the daemon kept that its agents
/// ran with, which inherits nothing.
pub struct Environments {
    home: PathBuf,
    acp_sessions: Option<PathBuf>,
    configured: Vec<BTreeMap<String, OsString>>,
    inherited: Environment,
    nothing: Environment,
}

impl Environments {
    /// Those of the agents of the Shoal at `paths` that ran for `space`,
    /// whose sessions served over ACP they find too.
    pub fn of_space(
        (paths, space): (&Paths, &SpaceId),
        agent_environments: &[BTreeMap<String, String>],
        inherited: &Environment,
    ) -> Self {
        Self {
            acp_sessions: Some(paths.acp_sessions(space)),
            ..Self::new(&paths.home, agent_environments, inherited)
        }
    }

    /// Those under `home`, which find no session served over ACP: Shoal
    /// keeps each space's apart.
    pub fn new(
        home: &Path,
        agent_environments: &[BTreeMap<String, String>],
        inherited: &Environment,
    ) -> Self {
        let configured = agent_environments
            .iter()
            .map(|environment| {
                environment
                    .iter()
                    .map(|(name, value)| (name.clone(), value.into()))
                    .collect()
            })
            .collect();
        Self {
            home: home.to_owned(),
            acp_sessions: None,
            configured,
            inherited: inherited.clone(),
            nothing: Environment::default(),
        }
    }

    /// [`Self::new`] with the tools' default locations under `home` in
    /// place of this process's environment, which it never reads.
    pub fn recorded(home: &Path, agent_environments: &[BTreeMap<String, String>]) -> Self {
        Self::new(home, agent_environments, &Environment::default())
    }

    pub fn each(&self) -> Vec<AgentEnvironment<'_>> {
        static NOTHING: BTreeMap<String, OsString> = BTreeMap::new();
        let own = self.environment(&NOTHING, &self.inherited);
        let kept =
            (self.configured.iter()).map(|configured| self.environment(configured, &self.nothing));
        std::iter::once(own).chain(kept).collect()
    }

    /// The environment that `configured` and `inherited` make under its
    /// home, with its space's sessions served over ACP.
    fn environment<'a>(
        &'a self,
        configured: &'a BTreeMap<String, OsString>,
        inherited: &'a Environment,
    ) -> AgentEnvironment<'a> {
        AgentEnvironment {
            acp_sessions: self.acp_sessions.as_deref(),
            ..AgentEnvironment::new(&self.home, configured, inherited)
        }
    }
}

pub trait Store: Sync {
    fn session_dir(&self, environment: &AgentEnvironment) -> Result<PathBuf>;

    /// The files of session `id` in `directory`, which
    /// [`Self::session_dir`] gave, relative to it.
    fn session_files(&self, directory: &Path, id: &str) -> std::io::Result<SessionFiles>;

    fn parser(&self) -> agent_sessions::Session;

    /// Whether the files hold the agent's own state of the session, which
    /// an agent on another machine needs to fork it.
    fn holds_agent_state(&self) -> bool {
        true
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SessionFiles {
    pub transcript: Option<PathBuf>,
    pub files: Vec<PathBuf>,
}

pub fn store(kind: IntegrationKind) -> Option<&'static dyn Store> {
    match kind {
        IntegrationKind::Claude => Some(&claude::Claude),
        IntegrationKind::Codex => Some(&codex::Codex),
        IntegrationKind::Acp => Some(&acp::Acp),
        IntegrationKind::None => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub directory: PathBuf,
    pub files: SessionFiles,
}

impl Found {
    pub fn paths(&self) -> impl Iterator<Item = (PathBuf, PathBuf)> + '_ {
        let files = self.files.files.iter();
        files.map(|file| (self.directory.join(file), file.clone()))
    }
}

pub fn find(
    store: &dyn Store,
    environments: &[AgentEnvironment],
    id: &str,
) -> Result<Option<Found>> {
    if !is_file_name(id) {
        return Ok(None);
    }
    for environment in environments {
        let directory = store.session_dir(environment)?;
        let files = store.session_files(&directory, id)?;
        if !files.files.is_empty() {
            return Ok(Some(Found { directory, files }));
        }
    }
    Ok(None)
}

/// Whether `id` names a single file, so a session ID cannot reach outside
/// the directory it is looked up in.
fn is_file_name(id: &str) -> bool {
    let mut components = Path::new(id).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    )
}

/// Every file under `directory`, or with `files` false every directory in
/// it, relative to `base`, following no links; none when it is missing.
fn files_under(base: &Path, directory: &Path, files: bool) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut pending = vec![directory.to_owned()];
    while let Some(directory) = pending.pop() {
        let entries = match std::fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            let kind = entry.file_type()?;
            let wanted = match files {
                true => kind.is_file(),
                false => kind.is_dir(),
            };
            if wanted && let Ok(relative) = entry.path().strip_prefix(base) {
                found.push(relative.to_owned());
            }
            if files && kind.is_dir() {
                pending.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests;
