//! The dialogue in which the daemon settles a start or creation, which a
//! terminal answers by picking what the daemon leaves open.
//! `docs/design/spaces.md` (Settling a start) describes it.
use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::launches::{
    Launch,
    settling::{Answer, Answers, Dialogue, OpenChoice, Settled, Settling, Starts},
};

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
    /// A dialogue that checks only the arguments found nothing to refuse.
    Checked,
}

/// Settle `launch`, which takes each answer, as the daemon asks.
pub(in crate::cli::commands) async fn settle(
    ctx: &Context,
    launch: &mut Launch,
    starts: Starts,
) -> Result<Outcome> {
    held(ctx, launch, dialogue(ctx, starts, false)).await
}

/// Refuse what the arguments of `launch` refuse, before this process's own
/// pickers, such as the copy's, fill the rest of it. A repository it names
/// that none registered is is offered for registration first.
pub(in crate::cli::commands) async fn check_arguments(
    ctx: &Context,
    mut launch: Launch,
    starts: Starts,
) -> Result<()> {
    match held(ctx, &mut launch, dialogue(ctx, starts, true)).await? {
        Outcome::Checked => Ok(()),
        Outcome::Settled(_) | Outcome::Resume(_) => {
            bail!("the daemon settled a start whose arguments it was to check")
        }
    }
}

/// Without a terminal the caller answers nothing, so the daemon takes the
/// defaults or refuses; one without a picker answers only prompts.
fn dialogue(ctx: &Context, starts: Starts, arguments_only: bool) -> Dialogue {
    let answers = match (ui::can_pick(ctx), ctx.interactive()) {
        (true, _) => Answers::Picks,
        (false, true) => Answers::Prompts,
        (false, false) => Answers::Nothing,
    };
    Dialogue {
        answers,
        starts,
        arguments_only,
        ..Dialogue::default()
    }
}

/// Hold `dialogue` with the daemon until it ends, putting each answer
/// into `launch`.
async fn held(ctx: &Context, launch: &mut Launch, mut dialogue: Dialogue) -> Result<Outcome> {
    loop {
        let round = crate::client::launches::settle(&ctx.paths, launch.clone(), dialogue.clone());
        let open = match round.await? {
            Settling::Settled(settled) => return Ok(Outcome::Settled(settled)),
            Settling::Checked => return Ok(Outcome::Checked),
            Settling::Open(open) => open,
        };
        match answer(ctx, open).await? {
            Answered::Answer(answer) => answer.apply(launch, &mut dialogue),
            Answered::Resume(workspace) => return Ok(Outcome::Resume(workspace)),
        }
    }
}

/// The answer to an open choice, or the stopped agent resumed instead.
enum Answered {
    Answer(Answer),
    Resume(SpaceId),
}

async fn answer(ctx: &Context, open: OpenChoice) -> Result<Answered> {
    let answer = match open {
        OpenChoice::Registration { source, refusal } => registered(ctx, &source, refusal).await?,
        OpenChoice::Repository { options } => {
            let entries = ui::repository_choices(options).await;
            Answer::Repository(ui::pick(ctx, "Repository> ", entries)?.into())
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

/// Declining refuses the start as the daemon would have.
async fn registered(ctx: &Context, source: &str, refusal: String) -> Result<Answer> {
    match repositories::offer_registration(ctx, source).await? {
        Some(repository) => Ok(Answer::Repository(repository.id)),
        None => bail!(refusal),
    }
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
    match ui::stopped_agent_choice(ctx, &format!("Workspace {number}"))? {
        ui::StoppedAgentChoice::Resume => Ok(Answered::Resume(workspace)),
        ui::StoppedAgentChoice::Replace => Ok(Answered::Answer(Answer::Replace)),
        ui::StoppedAgentChoice::Cancel => bail!("start canceled"),
    }
}
