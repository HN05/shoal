//! Claude Code: its hooks deliver updates, report its turn state, wake it
//! when idle and make the worktrees a workspace's agent creates child
//! workspaces, and `.claude.json` records the directories it trusts.
use std::{ffi::OsString, path::Path};

use serde_json::{Value, json};

use super::{
    AgentEnvironment, AgentSpace, AgentWorkspace, Integration, Wake, hooks,
    trust::{CLAUDE_CODE, TrustFile},
};
use crate::{
    ai::IntegrationKind,
    state::{AgentState, TurnFailure},
    time::UnixTime,
};

pub(super) struct Claude;

impl Integration for Claude {
    /// Its settings carry the proxy's URL once the wrapper merges them, so
    /// a proxied launch's hooks are its plain ones.
    fn hook_args(&self, space: AgentSpace, _proxied: bool) -> std::io::Result<Vec<OsString>> {
        settings(space)
    }

    /// One `--mcp-config`, which adds to the servers Claude Code's own
    /// config names; its variadic form would take the prompt too.
    fn mcp_args(&self, servers: &[(&str, &crate::config::mcp::Server)]) -> Vec<OsString> {
        let servers: serde_json::Map<String, Value> = (servers.iter())
            .map(|(name, server)| {
                let server = json!({
                    "type": "stdio",
                    "command": server.command,
                    "args": server.args,
                    "env": server.env,
                });
                ((*name).to_owned(), server)
            })
            .collect();
        let config = json!({"mcpServers": servers});
        vec![format!("--mcp-config={config}").into()]
    }

    /// Every `--settings` becomes one with the proxy's URL, since Claude
    /// Code takes only the last.
    fn route_through_proxy(
        &self,
        args: &mut Vec<OsString>,
        routing: &super::Routing,
        environment: &AgentEnvironment,
    ) -> anyhow::Result<()> {
        settings::merge(args, routing, environment)
    }

    /// The `ANTHROPIC_BASE_URL` it would use, from the first of the settings
    /// it reads that names one, else its environment's, else Anthropic's API.
    fn default_upstream(
        &self,
        args: &[OsString],
        directory: &Path,
        variable: &dyn Fn(&str) -> Option<OsString>,
        home: &Path,
    ) -> anyhow::Result<String> {
        let url = settings::ranked(args, directory, variable, home)?
            .iter()
            .find_map(|settings| settings["env"][BASE_URL].as_str().map(str::to_owned))
            .or_else(|| variable(BASE_URL)?.into_string().ok())
            .filter(|url| !url.is_empty());
        Ok(url.unwrap_or_else(|| ANTHROPIC_API.to_owned()))
    }

    /// Claude Code adds `ANTHROPIC_CUSTOM_HEADERS`, one per line, to each
    /// request, so the key joins those the agent has.
    fn proxy_environment(
        &self,
        key: &str,
        variable: &dyn Fn(&str) -> Option<OsString>,
    ) -> Vec<(&'static str, OsString)> {
        let mut headers = variable(CUSTOM_HEADERS).unwrap_or_default();
        if !headers.is_empty() {
            headers.push("\n");
        }
        headers.push(format!("{}: {key}", crate::proxy::KEY_HEADER));
        vec![(CUSTOM_HEADERS, headers)]
    }

    /// The 1-hour prompt cache, which Claude Code chooses itself only on a
    /// claude.ai login within its usage limits; an agent waiting for CI or a
    /// review often idles past the 5-minute one. Claude Code ranks this
    /// below a lifetime its settings or environment name.
    fn proxy_defaults(&self) -> &'static [(&'static str, &'static str)] {
        &[(PROMPT_CACHE_1H, "1")]
    }

    fn prompt_cache(
        &self,
        variable: &dyn Fn(&str) -> Option<OsString>,
        home: &Path,
    ) -> Option<std::time::Duration> {
        Some(prompt_cache::lifetime(variable, home))
    }

    /// Empty settings, which the wrapper's merge gives the proxy's URL.
    fn proxy_args(&self) -> Vec<OsString> {
        vec!["--settings".into(), "{}".into()]
    }

    /// Its hooks deliver updates and start its next turn with them.
    fn wakes(&self) -> Wake {
        Wake::Hook
    }

    fn reports_program_status(&self) -> bool {
        true
    }

    /// Esc.
    fn interrupt_key(&self) -> Option<&'static str> {
        Some("\x1b")
    }

    fn trust_file(&self) -> Option<&'static TrustFile> {
        Some(&CLAUDE_CODE)
    }

    /// `StopFailure` names Claude Code's error kind; a gateway such as a
    /// proxy reports an overloaded upstream as a server error.
    fn turn_failure(&self, event: &Value) -> Option<TurnFailure> {
        Some(match event["error"].as_str()? {
            "rate_limit" => TurnFailure::RateLimited,
            "overloaded" => TurnFailure::Overloaded,
            "server_error" => TurnFailure::ServerError,
            _ => TurnFailure::Other,
        })
    }

    /// `StopFailure` carries the upstream's error in `error_details`, and
    /// the error as Claude Code shows it in `last_assistant_message`.
    fn stated_reset(&self, event: &Value, now: UnixTime) -> Option<UnixTime> {
        ["error_details", "last_assistant_message"]
            .into_iter()
            .filter_map(|field| event[field].as_str())
            .find_map(|text| reset::stated(text, now))
    }

    fn subagent_change(&self, event: &Value) -> Option<crate::protocol::SubagentChange> {
        hooks::subagent_change(event)
    }

    fn plan_change(&self, event: &Value) -> Option<shoal_protocol::progress::ProgressChange> {
        plan::change(event)
    }

    fn tool_change(&self, event: &Value) -> Option<shoal_protocol::changes::ToolChange> {
        changes::change(event)
    }

    fn refusal_event(&self, event: &Value) -> Option<super::refused_calls::RefusalEvent> {
        refusals::event(event)
    }
}

/// One `--settings` carries every hook; Claude Code merges it with the user's
/// own settings, and a later `--settings` would replace it. Every agent
/// reports its turn's state and its subagents, is refused the timer tools
/// whose timers its stops would end, hears why auto mode refused a call
/// that combines a `shoal` command with others, and may run the commands
/// that finish its assignment; a workspace's agent also gets the worktree
/// and subagent hooks and tells auto mode that its branch is its own. For a
/// proxied agent the wrapper merges these with any others into the one that
/// names the proxy's URL, since these settings win over the user's own `env`
/// and the inherited environment.
fn settings(space: AgentSpace) -> std::io::Result<Vec<OsString>> {
    let shoal = hooks::shoal()?;
    let workspace = space.workspace();
    let subagents = match workspace {
        Some(_) => subagent_hooks(&shoal),
        None => Vec::new(),
    };
    let changes = workspace
        .map(|_| change_hooks(&shoal))
        .into_iter()
        .flatten();
    let groups = hooks::messages(&shoal)
        .chain(state_hooks(&shoal))
        .chain([hooks::plan(&shoal, IntegrationKind::Claude, plan::TOOLS)])
        .chain(hooks::subagent_reports(&shoal, IntegrationKind::Claude))
        .chain(subagents)
        .chain(changes)
        .chain(wake_hooks(&shoal))
        .chain([timers::refused()])
        .chain(refusals::hooks(&shoal));
    let mut settings = json!({
        "hooks": hooks::by_event(groups),
        "permissions": {"allow": lifecycle_rules()},
    });
    if let Some(own) = workspace.and_then(own_branch) {
        settings["autoMode"] = json!({"environment": ["$defaults", own]});
    }
    Ok(vec!["--settings".into(), settings.to_string().into()])
}

/// The auto-mode environment entry that names `workspace`'s branch as its
/// agent's own work, so that Claude Code's classifier, which reads settings
/// but not the agent's instructions, lets it push the rebased branch with
/// `--force-with-lease`; `None` for a workspace without a branch. The list
/// it joins starts with `$defaults`, which keeps Claude Code's own entries.
fn own_branch(workspace: AgentWorkspace) -> Option<String> {
    let branch = workspace.branch?;
    Some(format!(
        "**Shoal workspace**: this session is the agent of Shoal workspace `{}`, \
         working on Git branch `{branch}`. That branch, its commits and its pull \
         request are this agent's own work. Rebasing the branch and pushing it \
         with `git push --force-with-lease` is the normal workflow.",
        workspace.name
    ))
}

/// The Shoal commands with which an agent reports on and finishes its own
/// assignment, and stops the processes its commands left behind.
/// Claude Code's auto mode may refuse them as writes to an outside system;
/// the daemon still limits them to the agent's scope. Plain `stop` is not
/// among them: in the agent's own workspace it stops the agent.
const LIFECYCLE_COMMANDS: [&str; 8] = [
    "done",
    "ready",
    "send",
    "thread",
    "pr",
    "issue",
    "stop --processes",
    "stop --leftovers",
];

/// Rules allowing each lifecycle command, with or without arguments and
/// `--json`, as the agent's guidance spells them.
fn lifecycle_rules() -> Vec<String> {
    LIFECYCLE_COMMANDS
        .into_iter()
        .flat_map(|command| {
            ["shoal", "shoal --json"]
                .into_iter()
                .flat_map(move |shoal| {
                    let invocation = format!("{shoal} {command}");
                    [
                        format!("Bash({invocation})"),
                        format!("Bash({invocation} *)"),
                    ]
                })
        })
        .collect()
}

/// Each Claude Code hook event with the group that reports its state. A
/// session that starts, resumes or clears waits for its first turn. A
/// finished tool call, failed or not, means a permission prompt or question
/// was answered. No hook follows an interrupted turn, so Claude Code's notice
/// that its prompt has waited for input reports the turn finished. A turn an
/// API error ends reports its failure, which leaves the agent idle.
fn state_hooks(shoal: &str) -> Vec<(&'static str, Value)> {
    vec![
        hooks::session_start(shoal),
        (
            "UserPromptSubmit",
            hooks::state(shoal, None, AgentState::Working),
        ),
        (
            "PostToolUse",
            hooks::state(shoal, None, AgentState::Working),
        ),
        (
            "PostToolUseFailure",
            hooks::state(shoal, None, AgentState::Working),
        ),
        (
            "Notification",
            hooks::state(
                shoal,
                Some("permission_prompt|elicitation_dialog"),
                AgentState::Waiting,
            ),
        ),
        (
            "Notification",
            hooks::state(shoal, Some("idle_prompt"), AgentState::Idle),
        ),
        ("Stop", hooks::turn_ended(shoal, IntegrationKind::Claude)),
        (
            "StopFailure",
            hooks::turn_failed(shoal, IntegrationKind::Claude),
        ),
    ]
}

/// The groups that report what a workspace's agent's tool calls change:
/// a snapshotted tool before it runs and after it ends, failed or not,
/// and an edit tool after it ends.
fn change_hooks(shoal: &str) -> [(&'static str, Value); 3] {
    let group = |matcher| hooks::changes(shoal, IntegrationKind::Claude, Some(matcher));
    [
        ("PreToolUse", group(changes::SNAPSHOTTED)),
        ("PostToolUse", group(changes::CHANGING)),
        ("PostToolUseFailure", group(changes::SNAPSHOTTED)),
    ]
}

/// How long a worktree hook may take: creating one runs the child's setup.
const WORKTREE_TIMEOUT_SECS: u64 = 60 * 60;

/// The groups that tell each subagent which workspace it works in, create
/// the worktrees Claude Code asks for, as for a subagent with
/// `isolation: "worktree"`, as child workspaces, and finish them when it
/// removes one, instead of its own `git worktree` commands.
fn subagent_hooks(shoal: &str) -> Vec<(&'static str, Value)> {
    [
        ("WorktreeCreate", "worktree-create"),
        ("WorktreeRemove", "worktree-remove"),
    ]
    .into_iter()
    .map(|(event, command)| {
        let group = json!({"hooks": [{
            "type": "command",
            "command": format!("{shoal} internal {command}"),
            "timeout": WORKTREE_TIMEOUT_SECS,
        }]});
        (event, group)
    })
    .chain([hooks::subagent(shoal)])
    .collect()
}

/// How long the wake hook may wait for an update: a week, since an idle agent
/// should hear about a review whenever it arrives.
const WAKE_TIMEOUT_SECS: u64 = 7 * 24 * 60 * 60;

/// The groups that wait in the background for the next update and wake the
/// idle agent with it, after a turn that ends normally and after one an API
/// error ends, which fires `StopFailure` instead of `Stop`. Claude Code runs
/// the command in a shell it starts, whose parent is the agent; the shell
/// becomes the hook, marked as one that waits rather than works.
fn wake_hooks(shoal: &str) -> [(&'static str, Value); 2] {
    let group = json!({"hooks": [{
        "type": "command",
        "command": format!(
            "exec env {}=1 {shoal} internal wake --agent \"$PPID\"",
            crate::env::WAITING_HOOK
        ),
        "asyncRewake": true,
        "timeout": WAKE_TIMEOUT_SECS,
    }]});
    [("Stop", group.clone()), ("StopFailure", group)]
}

/// The variable, or setting in its settings' `env`, that names the URL
/// Claude Code sends its API requests to.
const BASE_URL: &str = "ANTHROPIC_BASE_URL";

/// Variables, or settings in its settings' `env`, whose credential Claude
/// Code uses in place of a claude.ai login.
const CREDENTIALS: [&str; 2] = ["ANTHROPIC_API_KEY", AUTH_TOKEN];

/// The variable, or setting, that gives Claude Code a bearer token.
const AUTH_TOKEN: &str = "ANTHROPIC_AUTH_TOKEN";

/// Where Claude Code sends its API requests without [`BASE_URL`].
const ANTHROPIC_API: &str = "https://api.anthropic.com";

/// The variable whose lines Claude Code adds to each request as headers.
const CUSTOM_HEADERS: &str = "ANTHROPIC_CUSTOM_HEADERS";

/// The variable that gives Claude Code the 1-hour prompt cache unless a
/// lifetime is set elsewhere.
const PROMPT_CACHE_1H: &str = "ENABLE_PROMPT_CACHING_1H";

mod changes;
mod plan;
mod prompt_cache;
mod refusals;
mod reset;
mod settings;
mod timers;

#[cfg(test)]
mod tests;
