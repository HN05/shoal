use shoal_ids::{agent_session_ids::AgentSessionId, space_ids::SpaceId};
use shoal_protocol::executions::TrackedAgent;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    time::Duration,
};

use anyhow::{Context as _, Result};

use crate::{
    agent::{Agent, ModelChoice},
    agent_hooks::delivery::Inbox,
    agents::{AgentHome, HomeRecords},
    caller::Caller,
    client::connection::CommandPaths,
    model::ExecutionPlan,
    protocol::ConfigTarget,
};
use shoal_core::execution::recovery::{
    Ending, LastSession, LastSessionExt as _, Recovery, resumed_prompt,
};
use shoal_core::named_commands::{self, Commands};
use shoal_protocol::space_names::SpaceSelector;

struct RestoreCommand<'a> {
    paths: &'a CommandPaths,
    settings: &'a crate::config::Effective,
    name: &'a Agent,
    home: AgentHome<'a>,
    prompt: Option<&'a OsStr>,
    model_args: Vec<OsString>,
    /// Only the agent's built-in resume arguments carry the mode's rules.
    instruction_args: Vec<OsString>,
}

impl RestoreCommand<'_> {
    /// The configured command is the user's own, so Shoal adds no rules to it.
    async fn configured(self, argv: &[String]) -> Result<(Vec<OsString>, bool)> {
        let carries = self.prompt.is_some() && argv.iter().any(|arg| arg.contains(PROMPT));
        let commands = self.commands(&self.settings.resume_commands);
        let mut command = self.expand(&commands, vec![]).await?;
        crate::agents::insert_options(&mut command, self.model_args);
        // Without Shoal's hooks it still goes through the agent's proxy.
        crate::agents::with_proxy_args(self.settings, self.name, &mut command);
        Ok((command, carries))
    }

    async fn resumed(mut self, mut args: Vec<OsString>) -> Result<Vec<OsString>> {
        args.extend(std::mem::take(&mut self.model_args));
        args.extend(std::mem::take(&mut self.instruction_args));
        args.extend(crate::homes::args(self.paths, self.home, self.settings, self.name).await?);
        let takes_field = self
            .settings
            .launchers
            .get(self.name.name())
            .is_some_and(|argv| argv.iter().any(|arg| arg.contains(PROMPT)));
        if let Some(prompt) = self.prompt.filter(|_| !takes_field) {
            args.push(prompt.to_owned());
        }
        let commands = self.commands(&self.settings.launchers);
        self.expand(&commands, args).await
    }

    fn commands<'c>(&self, commands: &'c Commands) -> Cow<'c, Commands> {
        match self.prompt {
            Some(_) => Cow::Borrowed(commands),
            None => Cow::Owned(named_commands::without_argument(
                commands,
                self.name.name(),
                PROMPT,
            )),
        }
    }

    async fn expand(&self, commands: &Commands, args: Vec<OsString>) -> Result<Vec<OsString>> {
        let prompt = self.prompt.unwrap_or_default();
        let fields = [(PROMPT, prompt)];
        crate::homes::expand(
            self.paths,
            self.home.space,
            commands,
            self.name.name(),
            args,
            &fields,
        )
        .await
    }
}

const PROMPT: &str = "{prompt}";

pub struct Restored<'a> {
    pub agent: &'a Agent,
    pub model: &'a ModelChoice,
    pub mode: &'a crate::config::modes::ModeName,
    pub narrowing: crate::config::permissions::PermissionsConfig,
    pub session: Option<&'a AgentSessionId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreFrom {
    /// The session the agent saved, or without one, what its tool resumes.
    Saved,
    /// This machine lacks the transcript of the session it saved, which its
    /// tool cannot resume.
    FirstLaunch,
}

impl RestoreFrom {
    pub fn of(session: Option<&AgentSessionId>, transcript: Option<bool>) -> Self {
        match (session, transcript) {
            (Some(_), Some(false)) => Self::FirstLaunch,
            _ => Self::Saved,
        }
    }

    pub async fn look_up(
        caller: Caller<'_>,
        space: &SpaceId,
        space_environment: &BTreeMap<String, OsString>,
        agent: &Agent,
        session: Option<&AgentSessionId>,
    ) -> Self {
        let paths = caller.paths;
        let Some(saved) = session else {
            return Self::Saved;
        };
        let transcript = async {
            let selector = SpaceSelector::id(space);
            let configured = launch_environment(paths, &selector, space_environment, agent).await?;
            let transcripts = crate::client::transcripts::session_transcript;
            transcripts(paths, space.clone(), (configured, caller.env), agent, saved).await
        };
        let transcript = transcript.await.unwrap_or_else(|error| {
            eprintln!("warning: cannot tell whether session {saved} remains: {error:#}");
            None
        });
        Self::of(session, transcript)
    }

    /// A restore that cannot resolve the `[env]` keeps the saved session.
    pub async fn look_up_in(
        caller: Caller<'_>,
        space: &crate::model::Space,
        agent: &Agent,
        session: Option<&AgentSessionId>,
    ) -> Self {
        let paths = caller.paths;
        let Some(saved) = session else {
            return Self::Saved;
        };
        let environment = match crate::settings::configured_environment(paths, space).await {
            Ok(environment) => environment,
            Err(error) => {
                eprintln!("warning: cannot tell whether session {saved} remains: {error:#}");
                return Self::Saved;
            }
        };
        Self::look_up(caller, &space.id, &environment, agent, session).await
    }
}

/// Restores nothing when resolving fails.
pub(super) async fn for_launch(
    caller: Caller<'_>,
    workspace: &SpaceSelector,
    agent: &TrackedAgent,
) -> Recovery {
    let restored = Restored {
        agent: &agent.name,
        model: &agent.model,
        mode: &agent.mode,
        narrowing: agent.narrowing,
        session: None,
    };
    let resolved = resolve_in(caller, workspace, restored, Ending::default()).await;
    resolved.unwrap_or_else(|error| {
        eprintln!("warning: automatic agent recovery unavailable: {error:#}");
        unrecoverable(agent)
    })
}

pub(super) fn unrecoverable(agent: &TrackedAgent) -> Recovery {
    Recovery {
        agent: agent.name.normalized(),
        model: agent.model.clone(),
        mode: agent.mode.clone(),
        narrowing: agent.narrowing,
        command: vec![],
        automatic: false,
        handoff_delivered: false,
        proxy: None,
    }
}

async fn resolve_in(
    caller: Caller<'_>,
    space: &SpaceSelector,
    restored: Restored<'_>,
    ending: Ending<'_>,
) -> Result<Recovery> {
    let paths = caller.paths;
    let records = crate::homes::records(paths, space).await?;
    resolve(caller, records.home(), restored, None, ending).await
}

async fn restore_in(
    caller: Caller<'_>,
    space: &SpaceSelector,
    restored: Restored<'_>,
    ending: Ending<'_>,
) -> Result<Recovery> {
    let paths = caller.paths;
    let records = crate::homes::records(paths, space).await?;
    resolve_trusted(caller, &records, restored, None, ending).await
}

pub async fn resolve_trusted(
    caller: Caller<'_>,
    space: &HomeRecords,
    restored: Restored<'_>,
    handoff: Option<&str>,
    ending: Ending<'_>,
) -> Result<Recovery> {
    crate::launch::trust_restored(caller, space, &restored.agent.normalized()).await;
    resolve(caller, space.home(), restored, handoff, ending).await
}

/// Restore the `restored` session, which ended as `ending` says. A session
/// that ended mid-turn is asked to continue and told about its stop. Any
/// other waits, or with resume arguments takes the updates that wait for
/// it. Either is told `handoff` where the command accepts a prompt: with
/// resume arguments and `{prompt}` in its `resume_command`.
///
/// Resume arguments restore its session when known, and otherwise the
/// latest session in `home`, with its model and
/// effort.
pub async fn resolve(
    caller: Caller<'_>,
    home: AgentHome<'_>,
    restored: Restored<'_>,
    handoff: Option<&str>,
    ending: Ending<'_>,
) -> Result<Recovery> {
    let paths = caller.paths;
    let settings =
        crate::settings::of(paths, ConfigTarget::Space(SpaceSelector::id(home.id()))).await?;
    let name = restored.agent.normalized();
    // A restore of an agent config turned off waits, as one it cannot
    // run with its model does.
    anyhow::ensure!(
        !settings.turned_off(&name),
        "{name} is turned off: its [agents] entry sets enabled = false"
    );
    anyhow::ensure!(
        !crate::agents::agent_integration(&settings, &name)
            .launch()
            .resumes_sessions(),
        "a launch resumes the sessions of {name}, not a restore command"
    );
    let configured = settings.resume_commands.get(name.name());
    let resume_args = settings
        .launch(&name)
        .arguments
        .resume_args(restored.session);
    let automatic = configured.is_some() || resume_args.is_some();
    let message = match resumed_prompt(ending, handoff) {
        Some(message) => Some(message),
        // A configured command runs without the hooks that deliver them.
        None if configured.is_none() => restored_updates(paths, home, &settings, &name).await,
        None => None,
    };
    let restore = RestoreCommand {
        paths,
        settings: &settings,
        name: &name,
        home,
        prompt: message.as_deref().map(OsStr::new),
        // A restore runs with what the agent ran with, or not at all, so
        // the record stays for once its templates take the values again.
        model_args: crate::agents::model_args(&settings, &name, restored.model)?,
        instruction_args: crate::agents::restored_instruction_args(
            (
                &settings,
                crate::terminal::typed_prompts(&settings, caller.env),
            ),
            &name,
            home,
            restored.mode,
        ),
    };
    let (command, handoff_delivered) = match (configured, resume_args) {
        (Some(argv), _) => restore.configured(argv).await?,
        (None, Some(args)) => (restore.resumed(args).await?, true),
        (None, None) => (vec![], false),
    };
    let proxy = crate::agents::launch_proxy(&settings, &name)?.cloned();
    Ok(Recovery {
        agent: name,
        model: restored.model.clone(),
        mode: restored.mode.to_owned(),
        narrowing: restored.narrowing,
        command,
        automatic,
        handoff_delivered: handoff_delivered && handoff.is_some(),
        proxy,
    })
}

/// The wake prompt with the updates that wait for it in `home`, once they
/// settle, when its agent has the hook that acknowledges them; otherwise
/// nothing, so that it waits for them, as it does when the daemon cannot say,
/// which a later wake makes up for.
pub async fn restored_updates(
    paths: &CommandPaths,
    home: AgentHome<'_>,
    settings: &crate::config::Effective,
    name: &Agent,
) -> Option<String> {
    crate::agents::prompt_wake(settings.integration(name))?;
    let inbox = Inbox::of_home(home);
    let settled = async {
        if !inbox.waiting(paths).await? {
            return Ok(None);
        }
        let next = tokio::time::timeout(SETTLE_LIMIT, inbox.next(paths, false));
        let updates = next.await.context("the updates did not settle in time")??;
        anyhow::Ok((!updates.superseded).then_some(updates))
    };
    match settled.await {
        Ok(updates) => inbox.wake_prompt(&updates?),
        Err(error) => {
            eprintln!("warning: cannot read the updates that wait for the agent: {error:#}");
            None
        }
    }
}

/// Longer than the six settle windows of 60 seconds at most that hold them.
const SETTLE_LIMIT: Duration = Duration::from_secs(7 * 60);

async fn launch_environment(
    paths: &CommandPaths,
    space: &SpaceSelector,
    space_environment: &BTreeMap<String, OsString>,
    agent: &Agent,
) -> Result<BTreeMap<String, OsString>> {
    let settings = crate::settings::of(paths, ConfigTarget::Space(space.clone())).await?;
    let mut configured = space_environment.clone();
    (settings.launch(agent).environment).layer(&mut configured, &paths.home);
    Ok(configured)
}

pub(super) struct Restoring<'a> {
    pub(super) recovery: &'a Recovery,
    pub(super) plan: &'a ExecutionPlan,
    pub(super) saved: Option<&'a LastSession>,
    pub(super) first_launch: Option<&'a [OsString]>,
}

/// The restore tells the agent why and when it stopped when that was mid-turn,
/// else runs its first launch once that session is gone, otherwise the restore
/// command resolved at launch.
pub(super) async fn restore_command(
    restoring: Restoring<'_>,
    caller: Caller<'_>,
) -> (Vec<OsString>, Option<shoal_core::proxy::Proxy>) {
    let Restoring {
        recovery,
        plan,
        saved,
        first_launch,
    } = restoring;
    let launched = || (recovery.command.clone(), recovery.proxy.clone());
    let Some(saved) = saved else {
        return launched();
    };
    let space = SpaceSelector::id(&plan.space.id);
    let session = saved.session.as_ref();
    let environment = &plan.environment;
    // Its restore command would resume the conversation its restart left
    // behind, the latest in its directory.
    if let Some(first_launch) = first_launch
        && saved.starts_fresh()
    {
        return (first_launch.to_vec(), recovery.proxy.clone());
    }
    if let Some(first_launch) = first_launch
        && RestoreFrom::look_up(
            caller,
            &plan.space.id,
            environment,
            &recovery.agent,
            session,
        )
        .await
            == RestoreFrom::FirstLaunch
    {
        eprintln!("shoal: the agent's saved session is gone; starting it as it first started");
        return (first_launch.to_vec(), recovery.proxy.clone());
    }
    let restored = Restored {
        narrowing: recovery.narrowing,
        agent: &recovery.agent,
        model: &recovery.model,
        mode: &recovery.mode,
        session,
    };
    match restore_in(caller, &space, restored, saved.ending()).await {
        Ok(resolved) if !resolved.command.is_empty() => (resolved.command, resolved.proxy),
        Ok(_) => launched(),
        Err(error) => {
            eprintln!("warning: cannot resolve the restore command: {error:#}");
            launched()
        }
    }
}

#[cfg(test)]
mod tests;
