//! The dialogue in which the daemon settles a start or creation, which a
//! terminal answers by picking what the daemon leaves open.
//! `docs/design/spaces.md` (Settling a start) describes it.
use anyhow::{Result, bail};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::launches::placing::Terminal;
use shoal_protocol::launches::{
    Launch,
    settling::{
        Answer, Answers, Dialogue, OpenChoice, OriginOption, Settled, Settling, SpacePurpose,
        Starts,
    },
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

use crate::{
    cli::{commands::repositories, context::Context, ui},
    forge::items::{
        link::{ItemKind, LinkKind},
        reference::ItemRef,
    },
};

/// How the dialogue ended.
pub(in crate::cli::commands) enum Outcome {
    Settled(Box<Settled>),
    /// The user resumed the stopped agent of this workspace instead.
    Resume(SpaceId),
}

/// Settle `launch`, which takes each answer, as the daemon asks, and which
/// the daemon places by what `terminal` reports. Without a terminal the
/// caller answers nothing, so the daemon takes the defaults or refuses; one
/// without a picker answers only prompts. Placement chooses none of the
/// `skipped` machines.
pub(in crate::cli::commands) async fn settle(
    ctx: &Context,
    launch: &mut Launch,
    (starts, skipped): (Starts, &[MemberId]),
    terminal: Terminal,
) -> Result<Outcome> {
    let answers = match (ui::can_pick(ctx), ctx.interactive()) {
        (true, _) => Answers::Picks,
        (false, true) => Answers::Prompts,
        (false, false) => Answers::Nothing,
    };
    let given = launch.clone();
    let mut dialogue = Dialogue {
        answers,
        starts,
        terminal,
        skipped: skipped.to_vec(),
        ..Dialogue::default()
    };
    loop {
        let round = crate::client::launches::settle(&ctx.paths, launch.clone(), dialogue.clone());
        let open = match round.await? {
            Settling::Settled(settled) => return Ok(Outcome::Settled(settled)),
            Settling::Open(open) => open,
            Settling::Placed { decision } => {
                dialogue.placed = Some(decision);
                continue;
            }
            // The machine placement chose dropped out between rounds, so
            // placement chooses again without it, asking afresh.
            Settling::DroppedOut { machine } => {
                dialogue.skipped.push(machine);
                dialogue.placed = None;
                dialogue.source = None;
                forget_settled_answers(launch, &given);
                continue;
            }
        };
        match answer(ctx, open, launch).await? {
            Answered::Answer(answer) => answer.apply(launch, &mut dialogue),
            Answered::Resume(workspace) => return Ok(Outcome::Resume(workspace)),
        }
    }
}

/// Takes back the answers a machine that no longer settles the start
/// offered, its mode, agent, branch and stopped agent, so the machine
/// placement chooses next offers its own. What every machine reads alike,
/// such as the repository and the spaces the start names, stays answered.
pub(in crate::cli::commands) fn forget_settled_answers(launch: &mut Launch, given: &Launch) {
    launch.mode = given.mode.clone();
    launch.agent = given.agent.clone();
    launch.branch = given.branch.clone();
    launch.replace = given.replace;
}

/// The answer to an open choice, or the stopped agent resumed instead.
enum Answered {
    Answer(Answer),
    Resume(SpaceId),
}

async fn answer(ctx: &Context, open: OpenChoice, launch: &Launch) -> Result<Answered> {
    let answer = match open {
        OpenChoice::Space { purpose } => {
            Answer::Space(purpose, picked_space(ctx, purpose, launch).await?)
        }
        OpenChoice::Registration { source, refusal } => registered(ctx, &source, refusal).await?,
        OpenChoice::Repository { options, elsewhere } => {
            picked_repository(ctx, options, elsewhere).await?
        }
        OpenChoice::Item {
            kind,
            label,
            options,
        } => Answer::Item(kind, picked_item(ctx, kind, label.as_deref(), options)?),
        OpenChoice::Run { options } => Answer::Run(picked_run(ctx, options)?),
        OpenChoice::Mode { options } => Answer::Mode(ui::pick_mode(ctx, &options)?),
        OpenChoice::Source => ui::pick_source(ctx)?,
        OpenChoice::Branch { options } => ui::pick_branch(ctx, options)?,
        OpenChoice::BranchName { refused } => Answer::BranchName(branch_name(ctx, refused)?),
        OpenChoice::Agent { options } => Answer::Agent(picked_agent(ctx, options)?),
        OpenChoice::StoppedAgent { id, number } => return stopped_agent(ctx, id, number),
    };
    Ok(Answered::Answer(answer))
}

/// The space for `purpose`, among those the request it makes reaches. The
/// daemon asks only where the start's directory gives none.
async fn picked_space(
    ctx: &Context,
    purpose: SpacePurpose,
    launch: &Launch,
) -> Result<SpaceSelector> {
    let fallback = |acting| ui::Fallback::CurrentDirectory(acting);
    match purpose {
        SpacePurpose::In => {
            let starting = super::start::starting();
            ui::select_workspace(ctx, None, fallback(&starting)).await
        }
        SpacePurpose::Copy => {
            let copying = super::copies::copying(launch.checkpoint);
            ui::select_workspace(ctx, None, fallback(&copying)).await
        }
        SpacePurpose::Fork => {
            let reading = ui::Acting::request(crate::client::agents::session);
            ui::select_space(ctx, None, fallback(&reading)).await
        }
    }
}

/// Declining refuses the start as the daemon would have.
async fn registered(ctx: &Context, source: &str, refusal: String) -> Result<Answer> {
    match repositories::offer_registration(ctx, source).await? {
        Some(repository) => Ok(Answer::Repository(repository.id)),
        None => bail!(refusal),
    }
}

/// This machine's repositories come first, then those only other machines
/// register, each with the machines that do. The only one is taken without
/// asking.
async fn picked_repository(
    ctx: &Context,
    here: Vec<shoal_protocol::model::Repository>,
    elsewhere: Vec<OriginOption>,
) -> Result<Answer> {
    let ids: Vec<String> = here
        .iter()
        .map(|repository| repository.id.to_string())
        .collect();
    let mut entries = ui::repository_choices(here).await;
    entries.extend(elsewhere.into_iter().map(|origin| {
        let label = format!("{}  on {}", origin.name, origin.machines.join(", "));
        (origin.url, label)
    }));
    let picked = match entries.as_slice() {
        [(only, _)] => only.clone(),
        _ => ui::pick(ctx, "Repository> ", entries)?,
    };
    Ok(match ids.contains(&picked) {
        true => Answer::Repository(picked.into()),
        false => Answer::Origin(picked),
    })
}

fn picked_item(
    ctx: &Context,
    kind: ItemKind,
    label: Option<&str>,
    options: Vec<crate::forge::items::item::Item>,
) -> Result<u64> {
    let (prompt, noun) = match kind {
        ItemKind::Pr => ("Pull request> ", "pull requests"),
        _ => ("Issue> ", "issues"),
    };
    let described = match label {
        Some(label) => format!("{noun} labelled {label}"),
        None => noun.to_owned(),
    };
    ui::pick_item(ctx, prompt, &described, options)
}

fn picked_run(ctx: &Context, options: Vec<crate::forge::ci::run_action::Run>) -> Result<ItemRef> {
    let url = ui::pick_run(ctx, "CI run> ", "failing CI runs", options)?;
    ItemRef::parse_kind(LinkKind::Ci, &url)
}

/// `refused` says why the name typed before was refused.
fn branch_name(ctx: &Context, refused: Option<String>) -> Result<String> {
    if let Some(refused) = refused {
        eprintln!("{refused}");
    }
    ui::input(ctx, "Branch name")
}

fn picked_agent(ctx: &Context, options: Vec<crate::agent::Agent>) -> Result<crate::agent::Agent> {
    let choices: Vec<_> = (options.iter())
        .map(|agent| (agent.clone(), agent.name()))
        .collect();
    ui::pick_choice(ctx, "Agent> ", &choices)
}

fn stopped_agent(
    ctx: &Context,
    workspace: SpaceId,
    number: shoal_ids::space_ids::SpaceNumber,
) -> Result<Answered> {
    match ui::stopped_agent_choice(
        ctx,
        &format!("Workspace {number}", number = Selector::from(number)),
    )? {
        ui::StoppedAgentChoice::Resume => Ok(Answered::Resume(workspace)),
        ui::StoppedAgentChoice::Replace => Ok(Answered::Answer(Answer::Replace)),
        ui::StoppedAgentChoice::Cancel => bail!("start canceled"),
    }
}

#[cfg(test)]
mod tests;
