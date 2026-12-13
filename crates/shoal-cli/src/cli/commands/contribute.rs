use crate::cli::context::CommandContext;
use anyhow::Result;

use crate::{
    agent::Agent,
    cli::{
        args::create::{ContributeArgs, StartArgs},
        context::Context,
        output::Palette,
        ui,
    },
    client::repositories::{self, ContributionHold},
    config::modes::ModeName,
    model::Repository,
};

impl crate::cli::leaf::LeafCommand for ContributeArgs {
    const PATH: &'static [&'static str] = &["contribute"];
    const EFFECT: crate::cli::leaf::Effect = crate::cli::leaf::Effect::Action;
    type Output = crate::client::output::starts::Start;
}

pub(super) async fn contribute(
    ctx: &CommandContext<ContributeArgs>,
    args: ContributeArgs,
) -> Result<i32> {
    let ContributeArgs {
        here,
        focus,
        wait,
        target,
        branch,
        agent,
        now,
        model,
        args,
    } = args;
    super::start::ensure_scope_token(ctx)?;
    let target = ui::named_start_target(ctx, target).await?;
    let source = match target.linked_repository() {
        Some(linked) => linked.repository_url(),
        None => target.to_string(),
    };
    // Held until the command ends, so cleanup cannot remove the clone while
    // a picker is open.
    let (repo, _hold) = register(ctx, source, agent.clone()).await?;
    let start = StartArgs {
        here,
        focus,
        wait,
        now,
        agent,
        model,
        args,
        branch,
        repository: target.linked_repository().is_some().then_some(target),
        repository_override: Some(repo.id.to_string()),
        mode: Some(ModeName::DEFAULT),
        ..Default::default()
    };
    super::start::run(ctx, start).await
}

/// The daemon refuses an `agent` that cannot start here before it
/// registers, which may fork and clone. A repository registered otherwise needs no hold.
async fn register(
    ctx: &Context,
    source: String,
    agent: Option<Agent>,
) -> Result<(Repository, Option<ContributionHold>)> {
    let search_path = crate::env::inherited_path();
    let registering = repositories::register_contribution(&ctx.paths, source, agent, search_path);
    let (contribution, hold) = ctx
        .progress("Registering contribution", registering)
        .await?;
    let repo = contribution.repository;
    let label = ui::repository_label(&repo, Palette::stderr(ctx.json));
    if !repo.contribution {
        eprintln!("Using {label}. Shoal will keep this repository registered");
        return Ok((repo, None));
    }
    match contribution.fork {
        Some(fork) => {
            eprintln!("Registered {label}. Git will push branches to your fork {fork}")
        }
        None => eprintln!("Registered {label}. Git will push branches directly to this repository"),
    }
    Ok((repo, Some(hold)))
}
