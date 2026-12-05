//! The registered repositories of this machine, then the other joined
//! machines'.
use anyhow::Result;
use shoal_client::output::repositories::ListedRepository as Listed;

use super::elsewhere;
use crate::cli::{
    args::repository::RepoLsArgs,
    context::CommandContext,
    leaf::LeafCommand,
    output::{Palette, Style},
    ui,
};

impl LeafCommand for RepoLsArgs {
    const PATH: &'static [&'static str] = &["repo", "ls"];
    type Output = Vec<Listed>;
}

pub(super) async fn list(ctx: &CommandContext<RepoLsArgs>) -> Result<i32> {
    let here = crate::client::repositories::list(&ctx.paths).await?;
    let (others, _) = elsewhere::registered_or_left_out(ctx).await;
    let listed: Vec<Listed> = (here.into_iter().map(Listed::Here))
        .chain(others.into_iter().map(Listed::Elsewhere))
        .collect();
    ctx.show(listed, |listed| {
        for row in rows(listed, Palette::stdout(ctx.json)) {
            outln!("{row}");
        }
    })?;
    Ok(0)
}

/// A row for each repository: its number, name and source, the machine of
/// one another machine registers, and whether it is shared. A repository
/// another machine registers has the number the hub gave it.
fn rows(listed: &[Listed], palette: Palette) -> Vec<String> {
    let rows = (listed.iter()).map(|listed| {
        let (number, name, source, machine, shared) = match listed {
            Listed::Here(repo) => (
                repo.number.to_string(),
                repo.display_name().to_owned(),
                repo.source.clone(),
                String::new(),
                repo.shared_url.is_some(),
            ),
            Listed::Elsewhere(other) => (
                other.registered.number.to_string(),
                other.name().to_owned(),
                other.source().to_owned(),
                format!("on {}", other.machine),
                other.registered.shared,
            ),
        };
        let shared = match shared {
            true => "shared".to_owned(),
            false => String::new(),
        };
        [
            (number, Some(Style::Muted)),
            (name, Some(Style::Heading)),
            (source, Some(Style::Muted)),
            (machine, Some(Style::Muted)),
            (shared, Some(Style::Muted)),
        ]
    });
    ui::aligned(rows.collect(), palette)
}

#[cfg(test)]
mod tests;
