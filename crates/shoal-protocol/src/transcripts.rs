//! Where agent tools keep their sessions' files on this machine, such as a
//! session's transcript, and what a follow of them carries.
mod claude;
mod codex;
pub mod events;

use shoal_ids::execution_ids::ExecutionId;
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    path::{Component, Path, PathBuf},
};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{env::Environment, integrations::IntegrationKind};
use shoal_ids::agent_session_ids::AgentSessionId;

/// A file of an agent's session, copied unread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionFile {
    /// The agent whose session it belongs to.
    pub agent: crate::agent::Agent,
    pub session: AgentSessionId,
    /// Its path in the directory the agent keeps its sessions in.
    pub path: PathBuf,
    /// The length of its contents in the export.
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

/// A session file with its contents at `contents`.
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
    /// The execution the agent ran as, in a workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<ExecutionId>,
    /// Whether the agent runs in this session now.
    pub current: bool,
    /// The session of another tool whose work this one took over by a
    /// handoff, as `shoal convert agent` makes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continued_from: Option<HandedOverSession>,
}

/// A session on one side of a handoff of a space's work from one agent tool
/// to another: the agent, the session it reported, if it reported one, and
/// the tool whose format its files are in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HandedOverSession {
    pub agent: crate::agent::Agent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<AgentSessionId>,
    pub integration: IntegrationKind,
}

/// The sessions a space's agents reported, with what says where their
/// files are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceSessions {
    pub sessions: Vec<ReportedSession>,
    /// The tool of each agent with a session, by agent name, as the space's
    /// settings describe it.
    pub integrations: BTreeMap<crate::agent::Agent, IntegrationKind>,
    /// The `[env]` values the repository's tracked agents ran with.
    pub environments: Vec<BTreeMap<String, String>>,
}

/// A session a space's agent reported, with its files on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Transcript {
    #[serde(flatten)]
    pub session: ReportedSession,
    /// The conversation's file, when this machine has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// Every file of the session, the transcript included; none for a
    /// session whose files are elsewhere, or of an agent whose tool Shoal
    /// does not know.
    #[serde(default)]
    pub files: Vec<PathBuf>,
    /// Why its files could not be looked for.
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
    /// A reader that makes events of its files' bytes; `None` for a tool
    /// whose format Shoal does not read, whose bytes an app shows as they
    /// come.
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

/// Where a follow starts each of the session's files.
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
    /// The file's length when they were read, which tells a file its tool
    /// wrote again, shorter, from one sent again from its start.
    pub size: u64,
    /// The file got shorter since the follow last read it, as one its tool
    /// wrote again, so it comes again from 0 and what came of it before is
    /// gone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    /// The bytes, in standard base64.
    pub data: String,
}

impl SessionBytes {
    /// `bytes` of `file` from `offset`, the file then `size` long.
    pub fn new(file: PathBuf, offset: u64, size: u64, bytes: &[u8]) -> Self {
        use base64::Engine as _;
        Self {
            file,
            offset,
            size,
            reset: false,
            data: base64::engine::general_purpose::STANDARD.encode(bytes),
        }
    }

    /// The bytes it carries.
    pub fn bytes(&self) -> Result<Vec<u8>> {
        use base64::Engine as _;
        Ok(base64::engine::general_purpose::STANDARD.decode(&self.data)?)
    }
}

/// `sessions` with their files, wherever `inherited`, this process's
/// environment, under `home` or one their agents ran with put them.
pub fn locate(home: &Path, sessions: &SpaceSessions, inherited: &Environment) -> Vec<Transcript> {
    let environments = Environments::new(home, &sessions.environments, inherited);
    locate_in(&environments, sessions)
}

/// `sessions` with their files, wherever one of `environments` put them.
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
/// which the space whose `sessions` these are reported: wherever
/// [`locate`] looks for it under `home` from `inherited`, this process's
/// environment, or where the agent keeps its files with `configured`, the
/// environment it launches with now. `None` when
/// Shoal cannot tell: for an agent whose tool's files it cannot find, where
/// none of those places holds the tool's session directory, or when the
/// lookup fails.
pub fn has_transcript(
    (home, inherited): (&Path, &Environment),
    sessions: &SpaceSessions,
    configured: &BTreeMap<String, OsString>,
    agent: &crate::agent::Agent,
    session: &AgentSessionId,
) -> Option<bool> {
    let environments = Environments::new(home, &sessions.environments, inherited);
    let mut each = environments.each();
    each.push(AgentEnvironment::new(home, configured, inherited));
    has_transcript_in(&each, sessions, agent, session)
}

/// [`has_transcript`] in `environments`.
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

/// `session` with its files, kept as `store` keeps them, in the first of
/// `environments` that has them.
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

/// What an agent runs with, which says where its tool keeps its files: the
/// environment it inherits with `configured`, the workspace's `[env]` for
/// a tracked agent.
pub struct AgentEnvironment<'a> {
    pub home: &'a Path,
    pub configured: &'a BTreeMap<String, OsString>,
    /// What it inherits from the process that starts it.
    pub inherited: &'a Environment,
    /// The inherited variables its own environment removes.
    pub removed: &'a BTreeSet<String>,
}

impl<'a> AgentEnvironment<'a> {
    /// `inherited`, the environment of the process that starts it, with
    /// `configured`.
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
        }
    }

    /// `inherited`, the environment of the process that starts it, alone,
    /// which agents Shoal does not track, such as chats and desktop apps,
    /// run with.
    pub fn inherited(home: &'a Path, inherited: &'a Environment) -> Self {
        static NONE: BTreeMap<String, OsString> = BTreeMap::new();
        Self::new(home, &NONE, inherited)
    }

    /// Variable `name` as `configured` sets it, else as it is inherited
    /// unless removed.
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
    configured: Vec<BTreeMap<String, OsString>>,
    /// What the first, this process's, inherits.
    inherited: Environment,
    /// What the rest inherit: nothing.
    nothing: Environment,
}

impl Environments {
    /// The environments under `home` with `agent_environments`, the
    /// variables the daemon kept, the first inheriting `inherited`, this
    /// process's environment.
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

    /// Each environment, this process's first.
    pub fn each(&self) -> Vec<AgentEnvironment<'_>> {
        static NOTHING: BTreeMap<String, OsString> = BTreeMap::new();
        let own = AgentEnvironment::new(&self.home, &NOTHING, &self.inherited);
        let kept = (self.configured.iter())
            .map(|configured| AgentEnvironment::new(&self.home, configured, &self.nothing));
        std::iter::once(own).chain(kept).collect()
    }
}

/// How an agent tool keeps its sessions' files.
pub trait Store: Sync {
    /// The directory the tool keeps its sessions' files in, running in
    /// `environment`.
    fn session_dir(&self, environment: &AgentEnvironment) -> Result<PathBuf>;

    /// The files of session `id` in `directory`, which
    /// [`Self::session_dir`] gave, relative to it.
    fn session_files(&self, directory: &Path, id: &str) -> std::io::Result<SessionFiles>;

    /// A reader of a session's files, which makes events of their bytes.
    fn parser(&self) -> agent_sessions::Session;
}

/// A session's files in its tool's session directory, relative to it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SessionFiles {
    /// The conversation itself, when the session has one.
    pub transcript: Option<PathBuf>,
    /// Every file of the session, the transcript included.
    pub files: Vec<PathBuf>,
}

/// How the tool of an agent with integration `kind` keeps its sessions'
/// files; `None` for one whose files Shoal cannot find.
pub fn store(kind: IntegrationKind) -> Option<&'static dyn Store> {
    match kind {
        IntegrationKind::Claude => Some(&claude::Claude),
        IntegrationKind::Codex => Some(&codex::Codex),
        IntegrationKind::None => None,
    }
}

/// Where a session's files are: its tool's session directory, and its
/// files there.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub directory: PathBuf,
    pub files: SessionFiles,
}

impl Found {
    /// Each file of the session, where it is and by the name it is listed
    /// under.
    pub fn paths(&self) -> impl Iterator<Item = (PathBuf, PathBuf)> + '_ {
        let files = self.files.files.iter();
        files.map(|file| (self.directory.join(file), file.clone()))
    }
}

/// The files of session `id`, kept as `store` keeps them, in the first of
/// `environments` whose session directory has any; `None` when none has.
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
