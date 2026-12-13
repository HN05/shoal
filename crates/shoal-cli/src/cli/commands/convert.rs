use crate::cli::args::create::{ConvertAgentArgs, ConvertChatArgs, ConvertWorkspaceArgs};
use crate::cli::args::space_arg::SpaceArg;
use crate::cli::{context::CommandContext, leaf::Prints};
use anyhow::{Context as _, Result};
use shoal_protocol::reach::Question;
use shoal_refs::BranchName;

use super::{claims, issues::Issue};
use crate::client::output::convert::Converted;
use crate::client::preparation::Preparing;
use crate::{
    cli::{
        args::create::BranchArgs,
        context::Context,
        output::{Palette, Style},
        ui::{self, Acting, Fallback},
    },
    config::modes::ModeName,
    forge::items::reference::ItemInput,
    model::Workspace,
    protocol::{AgentChange, CreationOptions, ItemContext},
};
use shoal_protocol::{links::issue::Claim, space_names::SpaceSelector};

impl crate::cli::leaf::LeafCommand for ConvertWorkspaceArgs {
    const PATH: &'static [&'static str] = &["convert", "workspace"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = Converted;
}

impl crate::cli::leaf::LeafCommand for ConvertChatArgs {
    const PATH: &'static [&'static str] = &["convert", "chat"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = Converted;
}

impl crate::cli::leaf::LeafCommand for ConvertAgentArgs {
    const PATH: &'static [&'static str] = &["convert", "agent"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = shoal_protocol::protocol::AgentSwitch;
}

pub(super) async fn to_workspace(
    ctx: &CommandContext<ConvertWorkspaceArgs>,
    space: Option<SpaceArg>,
    branch: BranchArgs,
    mode: Option<ModeName>,
    agent: AgentChange,
) -> Result<i32> {
    // A supplied branch or base fails before the space picker opens.
    if let Some(branch) = &branch.branch {
        shoal_refs::check_branch_name(branch)?;
    }
    let base = ui::current_space_text(ctx, branch.base.clone()).await?;
    let converting = to_workspace_request(mode.clone(), agent.clone());
    let space = ui::maybe_space_of(ctx, space).await?;
    let chat = ui::select_space(ctx, space, own_space(ctx, &converting)).await?;
    let issue = match &branch.issue {
        Some(input) => Some(load_issue(ctx, &chat, input).await?),
        None => None,
    };
    let name = match (branch.branch, &issue) {
        (Some(name), _) => name,
        (None, Some(issue)) => issue.branch_name(),
        (None, None) => linked_issue_branch(ctx, &chat).await?,
    };
    let new = |claim| crate::client::conversions::NewWorkspace {
        chat: chat.clone(),
        branch: name.clone(),
        issue: issue.as_ref().map(|issue| issue.url.clone().into()),
        claim,
        base: base.clone(),
        // The workspace keeps the chat's name.
        options: CreationOptions {
            skip_setup: branch.skip_setup,
            disposable: false,
            ..Default::default()
        },
        mode: mode.clone(),
        agent: agent.clone(),
    };
    let started = claims::claimed(ctx, Claim::confirmed(branch.yes), async |claim| {
        let env = crate::env::without_secrets(&ctx.env);
        (crate::client::conversions::to_workspace(new(claim), env))
            .send(&ctx.paths)
            .await
    })
    .await?;
    let preparing = Preparing::follow(&ctx.paths, started).await?;
    let Some(workspace) = super::create::set_up(ctx, preparing).await? else {
        return Ok(1);
    };
    let text = format!(
        "Converted {} into a workspace {}. The agent will restart in the workspace after this turn",
        Palette::stdout(ctx.json).paint(Style::Heading, &workspace.name),
        super::preparation::location_phrase(&workspace),
    );
    report(ctx, &text, true, workspace)
}

pub(super) async fn to_chat(
    ctx: &CommandContext<ConvertChatArgs>,
    space: Option<SpaceSelector>,
    mode: Option<ModeName>,
    agent: AgentChange,
) -> Result<i32> {
    let converting = to_chat_request(mode.clone(), agent.clone());
    let workspace = ui::select_space(ctx, space, own_space(ctx, &converting)).await?;
    let workspace = (crate::client::conversions::to_chat(workspace, mode, agent))
        .send(&ctx.paths)
        .await?;
    let text = format!(
        "After this turn, {} will continue as a chat in the repository checkout. Shoal will keep branch {}",
        Palette::stdout(ctx.json).paint(Style::Heading, &workspace.name),
        workspace.branch().map(BranchName::as_str).unwrap_or("-"),
    );
    report(ctx, &text, false, workspace)
}

pub(super) async fn to_agent(
    ctx: &CommandContext<ConvertAgentArgs>,
    space: Option<SpaceSelector>,
    mode: Option<ModeName>,
    agent: AgentChange,
) -> Result<i32> {
    let switching = to_agent_request(mode.clone(), agent.clone());
    let space = ui::select_space(ctx, space, own_space(ctx, &switching)).await?;
    let switched = (crate::client::conversions::to_agent(space, mode, agent))
        .send(&ctx.paths)
        .await?;
    let name = Palette::stdout(ctx.json).paint(Style::Heading, &switched.space.name);
    let to = &switched.to;
    let text = match switched.at_once {
        true => format!(
            "{to} now handles {name}. The attached files contain copies of the previous agent's sessions"
        ),
        false => format!(
            "{to} will take over {name} after the current turn. The attached files contain copies of the previous agent's sessions"
        ),
    };
    ctx.emit(&text, *switched)?;
    Ok(0)
}

/// Where a conversion's space comes from without `--space`: an agent's own
/// space, or the user's current workspace, else a picker.
fn own_space<'a>(ctx: &Context, acting: &'a Acting) -> Fallback<'a> {
    match ctx.paths.is_scoped() {
        true => Fallback::OwnSpace,
        false => Fallback::Picker(acting),
    }
}

async fn load_issue(ctx: &Context, chat: &SpaceSelector, input: &ItemInput) -> Result<Issue> {
    super::issues::load(ctx, ItemContext::space(chat.clone()), input.clone()).await
}

async fn linked_issue_branch(ctx: &Context, chat: &SpaceSelector) -> Result<String> {
    let chats = crate::client::spaces::list(&ctx.paths, Question::Control)
        .await?
        .into_running_chats();
    let linked = (chats.iter())
        .find(|candidate| chat.selects(&candidate.id, candidate.number))
        .and_then(|chat| Some(chat.links.issue()?.url.clone()))
        .context("name the workspace's branch, or pass --issue or link the chat's issue first")?;
    Ok(load_issue(ctx, chat, &linked.into()).await?.branch_name())
}

fn report<C: Prints<Converted>>(
    ctx: &CommandContext<C>,
    text: &str,
    worktree: bool,
    workspace: Workspace,
) -> Result<i32> {
    ctx.emit(
        text,
        Converted {
            worktree,
            workspace,
        },
    )?;
    Ok(0)
}

/// The branch, which may still come from the chat's issue, decides nothing of
/// which spaces the conversion reaches.
pub(super) fn to_workspace_request(mode: Option<ModeName>, agent: AgentChange) -> Acting {
    Acting::request(move |chat| {
        let new = crate::client::conversions::NewWorkspace {
            chat,
            branch: "branch".into(),
            issue: None,
            claim: Claim::Sole,
            base: None,
            options: CreationOptions::default(),
            mode: mode.clone(),
            agent: agent.clone(),
        };
        crate::client::conversions::to_workspace(new, Default::default())
    })
}

pub(super) fn to_chat_request(mode: Option<ModeName>, agent: AgentChange) -> Acting {
    Acting::request(move |space| {
        crate::client::conversions::to_chat(space, mode.clone(), agent.clone())
    })
}

pub(super) fn to_agent_request(mode: Option<ModeName>, agent: AgentChange) -> Acting {
    Acting::request(move |space| {
        crate::client::conversions::to_agent(space, mode.clone(), agent.clone())
    })
}
