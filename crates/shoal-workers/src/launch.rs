mod acp;
pub mod desktop;
mod detached;
mod environment;
mod sessions;
mod tracked;
mod trust;

use crate::execution::restored_updates;
use crate::{client::output::starts::Started, report::Report};
use std::{ffi::OsString, path::Path};

use anyhow::{Context as _, Result};

use crate::{
    agent::{Agent, ModelChoice},
    agent_hooks::delivery::Inbox,
    agents::{
        AgentHome, HomeRecords, Integration, LeadingWords, TypedPrompts, agent_integration,
        ensure_forks, resolve_model, take_leading_words, trust::TrustFile,
    },
    caller::Caller,
    client::connection::CommandPaths,
    config::{Effective, modes, templates},
    env::Environment,
    model::RemovedSpace,
    protocol::ConfigTarget,
    subject::Subject,
};
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_protocol::executions::NewSession;
use shoal_protocol::space_names::SpaceSelector;

pub use desktop::{ensure_opens, hand_off};
pub use sessions::{install_kept_session_files, place_forked_sessions};

/// Settings are never cached across launches.
pub struct Launch {
    pub name: Agent,
    pub space: HomeRecords,
    pub settings: Effective,
    pub instructions: String,
    pub prompt: Option<String>,
    pub args: Vec<OsString>,
    /// The fork arguments lead the others as a subcommand does.
    pub fork: Vec<OsString>,
    /// An agent served over ACP asks for it in its protocol.
    pub origin: SessionOrigin,
    pub model: ModelChoice,
    pub mode: modes::ModeName,
    /// Applies whatever the mode's permissions are.
    pub narrowing: crate::config::permissions::PermissionsConfig,
    /// The replaced executions go once this one has started.
    pub replaces: Vec<ExecutionId>,
    pub new_session: bool,
}

/// How a launch that begins a new session when `begins` opens it, as
/// `prompted` with a first message or at an empty prompt.
fn new_session(begins: bool, prompted: bool) -> Option<NewSession> {
    begins.then_some(match prompted {
        true => NewSession::Prompted,
        false => NewSession::Unprompted,
    })
}

/// The launch's mode decides the rules of its system text and the instructions
/// after its subject.
pub enum Opening {
    /// A new session, with `note` after its mode's instructions.
    New {
        mode: modes::ModeName,
        subject: Option<Subject>,
        note: Option<String>,
    },
    /// A session told `message` as it is, such as one that replaces a stopped
    /// session.
    Told {
        mode: modes::ModeName,
        message: String,
    },
    /// In place of a stopped one whose session is gone, beginning as a first
    /// launch does.
    Anew {
        mode: modes::ModeName,
        subject: Option<Subject>,
        note: Option<String>,
    },
    /// In place of a session its restart left behind, told of that only
    /// `prompt`. Without one it opens with the updates that wait for it.
    Fresh {
        mode: modes::ModeName,
        prompt: Option<String>,
    },
    Resumed {
        mode: modes::ModeName,
        message: Option<String>,
    },
}

impl Opening {
    /// Moves nothing when `--prompt` gave the task or the agent's command takes
    /// the words itself.
    fn include_task(&mut self, integration: &dyn Integration, args: &mut Vec<String>) {
        let Self::New { subject, .. } = self else {
            return;
        };
        let without_prompt = |subject: &Subject| subject.prompt.is_none();
        let takes = match integration.leading_words() {
            LeadingWords::Arguments => false,
            LeadingWords::Prompt => subject.as_ref().is_some_and(without_prompt),
            LeadingWords::Unread => subject.as_ref().is_none_or(without_prompt),
        };
        let Some(task) = takes.then(|| take_leading_words(args)).flatten() else {
            return;
        };
        match subject {
            Some(subject) => {
                subject.text.push_str("\n\n");
                subject.text.push_str(&task);
            }
            None => *subject = Subject::for_start(None, Some(task)),
        }
    }

    fn waits_for_work(&self) -> bool {
        matches!(self, Self::Fresh { prompt: None, .. })
    }

    fn mode(&self) -> &modes::ModeName {
        match self {
            Self::New { mode, .. }
            | Self::Told { mode, .. }
            | Self::Anew { mode, .. }
            | Self::Fresh { mode, .. }
            | Self::Resumed { mode, .. } => mode,
        }
    }

    /// A launch begins a session when it starts from no fork and replaces no
    /// stopped session, unless it starts anew in place of one whose session is
    /// gone or left behind.
    fn begins_session(&self, options: &LaunchOptions) -> bool {
        let replaces = !options.replaces.is_empty();
        let new = options.origin == SessionOrigin::New;
        match self {
            Self::New { .. } => new && !replaces,
            Self::Anew { .. } | Self::Fresh { .. } => new,
            Self::Told { .. } | Self::Resumed { .. } => false,
        }
    }

    /// A session told a message as it is takes the rules with the fields of the
    /// issue its space links.
    fn brief(
        &self,
        (settings, typed_prompts): (&Effective, TypedPrompts),
        name: &Agent,
        home: AgentHome<'_>,
    ) -> Result<templates::Brief> {
        match self {
            Self::New {
                mode,
                subject,
                note,
            } => {
                let place = home.place(settings, name, typed_prompts);
                let brief = templates::brief(settings, mode, place, subject.as_ref())?;
                Ok(noted(brief, note.as_deref()))
            }
            Self::Anew {
                mode,
                subject,
                note,
            } => {
                let place = home.place(settings, name, typed_prompts);
                let brief = templates::brief(settings, mode, place, subject.as_ref())?;
                Ok(noted(brief, note.as_deref()))
            }
            Self::Fresh { mode, prompt } => {
                let place = home.place(settings, name, typed_prompts);
                let brief = templates::brief(settings, mode, place, None)?;
                Ok(templates::Brief {
                    first_message: prompt.clone(),
                    ..brief
                })
            }
            Self::Told { mode, message } => Ok(templates::Brief {
                system: home.system((settings, typed_prompts), name, mode)?,
                first_message: Some(message.clone()),
            }),
            Self::Resumed { mode, message } => Ok(templates::Brief {
                system: crate::agents::restored_system(
                    (settings, typed_prompts),
                    name,
                    home,
                    mode,
                )?,
                first_message: message.clone(),
            }),
        }
    }
}

fn noted(brief: templates::Brief, note: Option<&str>) -> templates::Brief {
    let Some(note) = note else {
        return brief;
    };
    let first_message = match brief.first_message {
        Some(first) => format!("{first}\n\n{note}"),
        None => note.to_owned(),
    };
    templates::Brief {
        first_message: Some(first_message),
        ..brief
    }
}

/// The agent of a space without a worktree, or one that waits for work, that
/// takes no instructions apart from its first message, as `takes_instructions`
/// says, gets them there. They go ahead of its subject, or else of the request
/// to wait for the user, since they start a turn before the user speaks.
fn delivered(
    brief: templates::Brief,
    home: AgentHome<'_>,
    takes_instructions: bool,
    waits_for_work: bool,
) -> templates::Brief {
    if takes_instructions || (home.space.worktree().is_some() && !waits_for_work) {
        return brief;
    }
    let templates::Brief {
        system,
        first_message,
    } = brief;
    templates::Brief {
        system: templates::chat_first_message(&system, first_message.as_deref())
            .unwrap_or_default(),
        first_message: None,
    }
}

#[derive(Default)]
pub struct LaunchOptions {
    pub replaces: Vec<ExecutionId>,
    pub origin: SessionOrigin,
    pub model: ModelRequest,
    /// Applies whatever the mode's permissions are.
    pub narrowing: crate::config::permissions::PermissionsConfig,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SessionOrigin {
    #[default]
    New,
    /// Only an agent served over ACP resumes a session through a launch.
    Resume(AgentSessionId),
    /// The forked session stays unchanged.
    Fork(AgentSessionId),
}

pub enum ModelRequest {
    /// The configured values fill in the rest.
    Override(ModelChoice),
    /// What a restored agent ran with, used as it is; a value it left to the
    /// tool stays the tool's.
    Kept(ModelChoice),
}

impl Default for ModelRequest {
    fn default() -> Self {
        Self::Override(ModelChoice::default())
    }
}

/// The alternatives are running in place or the agent's own way.
pub fn runs_in_session(agent: &Agent, settings: &Effective, env: &Environment) -> bool {
    !runs_its_own_way(agent, settings) && crate::terminal::keeps_agents_in_sessions(settings, env)
}

/// An agent whose integration runs it detached, such as Happy, leaves at once.
pub fn runs_its_own_way(agent: &Agent, settings: &Effective) -> bool {
    agent_integration(settings, agent).launch().is_detached()
}

pub async fn launch_agent(
    caller: Caller<'_>,
    report: &impl Report<Started>,
    agent: Agent,
    space: HomeRecords,
    mut opening: Opening,
    mut args: Vec<String>,
    options: LaunchOptions,
) -> Result<i32> {
    let home = space.home();
    let target = ConfigTarget::Space(SpaceSelector::id(home.id()));
    let settings = crate::settings::of(caller.paths, target).await?;
    let integration = agent_integration(&settings, &agent);
    let fork = match &options.origin {
        SessionOrigin::Fork(session) => {
            sessions::find_forked_session(caller, &space, (&settings, &agent), session).await;
            fork_args(&settings, &agent, session, home.path())?
        }
        SessionOrigin::Resume(_) => {
            ensure_resumes(integration.launch(), &agent)?;
            Vec::new()
        }
        SessionOrigin::New => Vec::new(),
    };
    let takes_instructions = match integration.launch() {
        crate::agents::Launch::App(app) => detached::takes_instructions(app, &settings),
        // The wrapper gives the agent its instructions with its session.
        crate::agents::Launch::Acp => true,
        crate::agents::Launch::Terminal => settings.launch(&agent).arguments.instructions.is_some(),
    };
    let typed_prompts = crate::terminal::typed_prompts(&settings, caller.env);
    opening.include_task(integration, &mut args);
    let brief = opening.brief((&settings, typed_prompts), &agent, home)?;
    let templates::Brief {
        system: instructions,
        first_message: prompt,
    } = delivered(brief, home, takes_instructions, opening.waits_for_work());
    let new_session = opening.begins_session(&options);
    let prompt = match &opening {
        Opening::Fresh { .. } => match prompt {
            Some(prompt) => Some(prompt),
            None => restored_updates(caller.paths, home, &settings, &agent).await,
        },
        _ if new_session && opens_with_alerts(&settings, &agent) => {
            with_waiting_alerts(prompt, opening_alerts(caller.paths, home).await)
        }
        _ => prompt,
    };
    let model = match options.model {
        ModelRequest::Override(requested) => resolve_model(&settings, &agent, requested),
        ModelRequest::Kept(model) => model,
    };
    let launch = Launch {
        name: agent,
        space,
        settings,
        instructions,
        prompt,
        args: args.into_iter().map(OsString::from).collect(),
        fork,
        origin: options.origin,
        model,
        mode: opening.mode().clone(),
        narrowing: options.narrowing,
        replaces: options.replaces,
        new_session,
    };
    match integration.launch() {
        crate::agents::Launch::Terminal => tracked::tracked(caller, integration, launch).await,
        crate::agents::Launch::App(app) => {
            detached::start(caller, report, integration, app, launch).await
        }
        crate::agents::Launch::Acp => acp::start(caller, report, launch).await,
    }
}

/// Whether a new session of `agent` opens with the alerts that wait for it:
/// a terminal agent's does when its prompt hook acknowledges them, as a
/// restore's waking prompt does.
fn opens_with_alerts(settings: &Effective, agent: &Agent) -> bool {
    let terminal = matches!(
        agent_integration(settings, agent).launch(),
        crate::agents::Launch::Terminal
    );
    terminal && crate::agents::prompt_wake(settings.integration(agent)).is_some()
}

/// The wake prompt of the alerts that wait for the agent of `home`, none
/// when none wait or they cannot be read.
async fn opening_alerts(paths: &CommandPaths, home: AgentHome<'_>) -> Option<String> {
    let inbox = Inbox::of_home(home);
    let read = async {
        if !inbox.waiting(paths).await? {
            return anyhow::Ok(None);
        }
        Ok(inbox.opening_prompt(&inbox.updates(paths).await?))
    };
    read.await.unwrap_or_else(|error| {
        eprintln!("warning: the agent opens without the alerts that wait for it: {error:#}");
        None
    })
}

/// The first message followed by the `alerts` that wait for the agent.
fn with_waiting_alerts(first_message: Option<String>, alerts: Option<String>) -> Option<String> {
    match (first_message, alerts) {
        (Some(first), Some(alerts)) => Some(format!("{first}\n\n{alerts}")),
        (first, alerts) => first.or(alerts),
    }
}

/// A restore command resumes those.
fn ensure_resumes(launch: crate::agents::Launch<'_>, name: &Agent) -> Result<()> {
    anyhow::ensure!(
        launch.resumes_sessions(),
        "cannot resume a session of {name} through a launch; its restore command resumes it"
    );
    Ok(())
}

pub fn fork_args(
    settings: &Effective,
    name: &Agent,
    session: &shoal_ids::agent_session_ids::AgentSessionId,
    directory: &Path,
) -> Result<Vec<OsString>> {
    ensure_forks(settings, name)?;
    let directory = directory
        .to_str()
        .context("cannot fork a session in a directory whose path is not UTF-8")?;
    Ok(settings
        .launch(name)
        .arguments
        .fork_args(session, directory)
        .unwrap_or_default())
}

pub fn interrupt_key(settings: &Effective, name: &Agent) -> Option<&'static str> {
    agent_integration(settings, name).interrupt_key()
}

/// Resuming does not trust it as a launch does. Failures only warn.
pub async fn trust_resumed(caller: Caller<'_>, space: &SpaceId, removed: &RemovedSpace) {
    let stopped = removed
        .agents
        .iter()
        .filter(|agent| agent.record.session.is_some())
        .map(|agent| agent.record.agent.clone());
    let last = removed
        .last_sessions
        .iter()
        .filter(|last| last.session.is_some())
        .map(|last| last.agent.clone());
    trust_for(caller, space, stopped.chain(last).collect()).await;
}

/// Failures only warn.
async fn trust_for(caller: Caller<'_>, space: &SpaceId, agents: Vec<Agent>) {
    if agents.is_empty() {
        return;
    }
    match crate::homes::records(caller.paths, &SpaceSelector::id(space)).await {
        Ok(records) => trust(caller, &records, &agents).await,
        Err(error) => eprintln!("warning: cannot trust the agents' directories: {error:#}"),
    }
}

/// A restore can give it directories its launch did not, such as, for a space
/// without a repository, those of the repositories registered since. Failures
/// only warn.
pub async fn trust_restored(caller: Caller<'_>, space: &HomeRecords, name: &Agent) {
    trust(caller, space, std::slice::from_ref(name)).await;
}

async fn trust(caller: Caller<'_>, space: &HomeRecords, agents: &[Agent]) {
    let paths = caller.paths;
    let home = space.home();
    let target = ConfigTarget::Space(SpaceSelector::id(home.id()));
    let settings = match crate::settings::of(paths, target).await {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!(
                "warning: cannot trust {} for its agents: {error:#}",
                home.path().display()
            );
            return;
        }
    };
    for name in agents {
        if let Some(file) = agent_integration(&settings, name).trust_file() {
            trust_tracked(caller, file, home, &settings, name).await;
        }
    }
}

async fn trust_tracked(
    caller: Caller<'_>,
    file: &TrustFile,
    home: AgentHome<'_>,
    settings: &Effective,
    name: &Agent,
) {
    let profile = &settings.launch(name).environment;
    let added = crate::homes::dirs(caller.paths, home, settings, name).await;
    trust::space(file, caller, home, profile, &added).await;
}

#[cfg(test)]
mod tests;
