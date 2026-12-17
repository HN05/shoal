//! Launching the agents Shoal runs, and handing a workspace to a desktop
//! app.
mod acp;
pub mod desktop;
mod detached;
mod environment;
mod sessions;
mod tracked;
mod trust;

use crate::{client::output::starts::Started, report::Report};
use std::{ffi::OsString, path::Path};

use anyhow::{Context as _, Result};

use crate::{
    agent::{Agent, ModelChoice},
    agents::{
        AgentHome, HomeRecords, Integration, LeadingWords, TypedPrompts, agent_integration,
        ensure_forks, resolve_model, take_leading_words, trust::TrustFile,
    },
    caller::Caller,
    config::{Effective, modes, templates},
    env::Environment,
    model::{RemovedSpace, Workspace},
    protocol::ConfigTarget,
    subject::Subject,
};
use shoal_ids::{agent_session_ids::AgentSessionId, execution_ids::ExecutionId};
use shoal_protocol::space_names::SpaceSelector;

pub use desktop::{ensure_opens, hand_off};
pub use sessions::{install_kept_session_files, place_forked_sessions};

/// One launch of an agent in a space, a ready workspace or a chat; settings
/// are never cached across launches.
pub struct Launch {
    pub name: Agent,
    /// The space's records as the daemon has them now.
    pub space: HomeRecords,
    pub settings: Effective,
    /// Shoal's guidance and the mode's rules.
    pub instructions: String,
    /// The first message, such as an issue with the mode's instructions.
    pub prompt: Option<String>,
    pub args: Vec<OsString>,
    /// The arguments that start the agent from a fork of a session, which
    /// lead the others as a subcommand does.
    pub fork: Vec<OsString>,
    /// The session it starts, which an agent served over ACP asks for in
    /// its protocol.
    pub origin: SessionOrigin,
    /// The model and effort it runs with.
    pub model: ModelChoice,
    /// The mode it starts in.
    pub mode: modes::ModeName,
    /// The permissions `--permission` gives the agent, whatever the mode's.
    pub narrowing: crate::config::permissions::PermissionsConfig,
    /// The executions whose saved agents and commands this one replaces,
    /// which go once it has started.
    pub replaces: Vec<ExecutionId>,
    /// Whether it begins a new session, rather than continuing or forking one.
    pub new_session: bool,
}

/// What an agent's launch is told: its mode decides the rules of its
/// system text and the instructions after its subject.
pub enum Opening {
    /// A new session, starting on `subject` when it has one, with `note`
    /// after its mode's instructions.
    New {
        mode: modes::ModeName,
        subject: Option<Subject>,
        note: Option<String>,
    },
    /// A session in `mode` told `message` as it is, such as one that
    /// replaces a stopped session.
    Told {
        mode: modes::ModeName,
        message: String,
    },
    /// A new session in place of a stopped one whose session is gone, which
    /// begins as a first launch does, on `subject` when it has one, with
    /// `note` after its mode's instructions.
    Anew {
        mode: modes::ModeName,
        subject: Option<Subject>,
        note: Option<String>,
    },
    /// A stopped session that continues in `mode`, told `message` when
    /// there is one.
    Resumed {
        mode: modes::ModeName,
        message: Option<String>,
    },
}

impl Opening {
    /// Move the task that leads `args` into a new session's first message,
    /// unless `--prompt` gave the task or the agent's command takes the
    /// words itself.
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

    fn mode(&self) -> &modes::ModeName {
        match self {
            Self::New { mode, .. }
            | Self::Told { mode, .. }
            | Self::Anew { mode, .. }
            | Self::Resumed { mode, .. } => mode,
        }
    }

    /// Whether a launch with `options` begins a new session: one that
    /// starts from no fork and replaces no stopped session, unless it
    /// starts anew in place of one whose session is gone.
    fn begins_session(&self, options: &LaunchOptions) -> bool {
        let replaces = !options.replaces.is_empty();
        let new = options.origin == SessionOrigin::New;
        match self {
            Self::New { .. } => new && !replaces,
            Self::Anew { .. } => new,
            Self::Told { .. } | Self::Resumed { .. } => false,
        }
    }

    /// The system text and first message of agent `name`'s launch in
    /// `home`; one told a message as it is takes the rules with the fields
    /// of the issue its space links.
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

/// `brief` with `note` ending its first message.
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

/// `brief` as an agent in `home` receives it. A chat's agent that takes no
/// instructions apart from its first message, as `takes_instructions`
/// says, gets them there. They go ahead of its subject, or else of the
/// request to wait for the user, since they start a turn before the user
/// speaks.
fn delivered(
    brief: templates::Brief,
    home: AgentHome<'_>,
    takes_instructions: bool,
) -> templates::Brief {
    if takes_instructions || matches!(home, AgentHome::Workspace(_)) {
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

/// How a launch relates to the agents around it.
#[derive(Default)]
pub struct LaunchOptions {
    /// As [`Launch::replaces`].
    pub replaces: Vec<ExecutionId>,
    pub origin: SessionOrigin,
    /// The model and effort the launch asks for.
    pub model: ModelRequest,
    /// The permissions `--permission` gives the agent, whatever the mode's.
    pub narrowing: crate::config::permissions::PermissionsConfig,
}

/// The session a launch starts.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SessionOrigin {
    #[default]
    New,
    /// The stopped session of this ID, which continues. Only an agent
    /// served over ACP resumes a session through a launch.
    Resume(AgentSessionId),
    /// A new session from a fork of this one, which stays unchanged.
    Fork(AgentSessionId),
}

/// The model and effort a launch asks for.
pub enum ModelRequest {
    /// Values over the configured ones, which fill in the rest.
    Override(ModelChoice),
    /// What a restored agent ran with, used as it is; a value it left to
    /// the tool stays the tool's.
    Kept(ModelChoice),
}

impl Default for ModelRequest {
    fn default() -> Self {
        Self::Override(ModelChoice::default())
    }
}

/// Whether a launch of `agent` under `settings` runs in a session the
/// terminal of the process that inherited `env` attaches to, rather than in
/// place or the agent's own way.
pub fn runs_in_session(agent: &Agent, settings: &Effective, env: &Environment) -> bool {
    !runs_its_own_way(agent, settings) && crate::terminal::keeps_agents_in_sessions(settings, env)
}

/// Whether a launch of `agent` under `settings` leaves the launching process
/// at once, as one its integration runs detached, such as Happy, does.
pub fn runs_its_own_way(agent: &Agent, settings: &Effective) -> bool {
    agent_integration(settings, agent).launch().is_detached()
}

/// Start an agent in `space`, a ready workspace or a chat as its records
/// say, giving it the prompt the way it accepts one.
pub async fn launch_agent(
    caller: Caller<'_>,
    report: &impl Report<Started>,
    agent: Agent,
    space: HomeRecords,
    mut opening: Opening,
    mut args: Vec<String>,
    options: LaunchOptions,
) -> Result<i32> {
    let home = space.home()?;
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
    } = delivered(brief, home, takes_instructions);
    let new_session = opening.begins_session(&options);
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

/// Refuse to resume a session of agent `name` through a launch that does
/// not resume sessions: a restore command resumes those.
fn ensure_resumes(launch: crate::agents::Launch<'_>, name: &Agent) -> Result<()> {
    anyhow::ensure!(
        launch.resumes_sessions(),
        "cannot resume a session of {name} through a launch; its restore command resumes it"
    );
    Ok(())
}

/// The arguments that start agent `name` in `directory` from a fork of
/// `session`, refusing an agent [`ensure_forks`] refuses.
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

/// The key that cancels the running turn of agent `name` under `settings`,
/// unless Shoal knows none.
pub fn interrupt_key(settings: &Effective, name: &Agent) -> Option<&'static str> {
    agent_integration(settings, name).interrupt_key()
}

/// Trust the path of `workspace`, reopened from `removed`, for each agent
/// whose session `shoal resume` continues there as a tracked agent, since
/// resuming does not trust it as a launch does. Failures only warn.
pub async fn trust_resumed(caller: Caller<'_>, workspace: &Workspace, removed: &RemovedSpace) {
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
    trust_for(caller, workspace, stopped.chain(last).collect()).await;
}

/// Trust the path of `workspace` for each of `agents` as a tracked launch
/// does. Failures only warn.
async fn trust_for(caller: Caller<'_>, workspace: &Workspace, agents: Vec<Agent>) {
    let paths = caller.paths;
    let settings =
        match crate::settings::of(paths, ConfigTarget::Space(SpaceSelector::id(&workspace.id)))
            .await
        {
            Ok(settings) => settings,
            Err(error) => {
                eprintln!(
                    "warning: cannot trust {} for its agents: {error:#}",
                    workspace.path.display()
                );
                return;
            }
        };
    for name in &agents {
        if let Some(trust) = agent_integration(&settings, name).trust_file() {
            let profile = &settings.launch(name).environment;
            let home = AgentHome::Workspace(workspace);
            let added = crate::homes::dirs(paths, home, &settings, name).await;
            trust::tracked(trust, caller, workspace, profile, &added).await;
        }
    }
}

/// Trust the directories agent `name`, restored in `space` now, works in,
/// as its tracked launch did: a restore can give it directories its launch
/// did not, such as, for a chat without a repository, those of the
/// repositories registered since. Failures only warn.
pub async fn trust_restored(caller: Caller<'_>, space: &HomeRecords, name: &Agent) {
    let paths = caller.paths;
    let settings = match space.home() {
        Ok(home) => crate::settings::of(paths, ConfigTarget::Space(SpaceSelector::id(home.id()))),
        // A chat without a home runs nowhere to trust.
        Err(_) => return,
    };
    match settings.await {
        Ok(settings) => {
            if let Some(trust) = agent_integration(&settings, name).trust_file() {
                trust_tracked(caller, trust, space, &settings, name).await;
            }
        }
        Err(error) => {
            eprintln!("warning: cannot trust the restored agent's directories: {error:#}")
        }
    }
}

/// Trust `space` and the other working directories agent `name` gets there
/// under `settings` in `trust`, its tool's config, for a tracked agent.
async fn trust_tracked(
    caller: Caller<'_>,
    trust: &TrustFile,
    space: &HomeRecords,
    settings: &Effective,
    name: &Agent,
) {
    let paths = caller.paths;
    let Ok(home) = space.home() else { return };
    let profile = &settings.launch(name).environment;
    let added = crate::homes::dirs(paths, home, settings, name).await;
    trust::space(trust, caller, space, profile, &added).await;
}

#[cfg(test)]
mod tests;
