use anyhow::Result;
use futures_util::{StreamExt, stream};
use shoal_protocol::reach::Question;

use crate::{
    cli::{
        args::resources::LeasesArgs,
        context::CommandContext,
        output::{Palette, Style},
    },
    client::output::{leases::LeaseListing, overviews::WorkspaceOverviewResult},
    model::Workspace,
};

/// Operations on the client type [`WorkspaceOverviewResult`] that only the
/// `shoal` command uses.
trait OverviewResultExt {
    fn failed(workspace: crate::model::Workspace, error: impl std::fmt::Display) -> Self;

    fn is_failed(&self) -> bool;
}

impl<T> OverviewResultExt for WorkspaceOverviewResult<T> {
    fn failed(workspace: crate::model::Workspace, error: impl std::fmt::Display) -> Self {
        Self::Failed {
            workspace: Box::new(workspace),
            error: error.to_string(),
        }
    }

    fn is_failed(&self) -> bool {
        matches!(self, Self::Failed { .. })
    }
}

/// Collect every workspace before reporting partial failures.
pub(super) async fn workspace_overviews<T>(
    ctx: &CommandContext<LeasesArgs>,
    request: impl AsyncFn(&Workspace) -> Result<T>,
    render: impl Fn(&T, Palette),
) -> Result<i32>
where
    Vec<WorkspaceOverviewResult<T>>: Into<LeaseListing>,
{
    let workspaces = crate::client::spaces::list(&ctx.paths, Question::Control)
        .await?
        .into_workspaces();
    let overviews = collect_workspace_overviews(&workspaces, request).await;
    let failed = overviews.iter().any(WorkspaceOverviewResult::is_failed);
    ctx.show_leases(overviews, |overviews| {
        let palette = Palette::stdout(ctx.json);
        for (workspace, overview) in workspaces.iter().zip(overviews) {
            let heading = palette.paint(Style::Heading, &workspace.name);
            match overview {
                WorkspaceOverviewResult::Ready(overview) => {
                    outln!("{heading}");
                    render(overview, palette);
                }
                WorkspaceOverviewResult::Failed { error, .. } => {
                    outln!("{heading}: {}", palette.paint(Style::Warning, error));
                }
            }
        }
    })?;
    Ok(i32::from(failed))
}

// Keep concurrent reads modest: each request opens several SQLite connections.
const WORKSPACE_OVERVIEW_CONCURRENCY: usize = 2;

async fn collect_workspace_overviews<T>(
    workspaces: &[Workspace],
    request: impl AsyncFn(&Workspace) -> Result<T>,
) -> Vec<WorkspaceOverviewResult<T>> {
    let mut pending = stream::iter(workspaces.iter().enumerate())
        .map(|(index, workspace)| {
            let request = &request;
            async move {
                let result = match request(workspace).await {
                    Ok(overview) => WorkspaceOverviewResult::Ready(overview),
                    Err(error) => {
                        WorkspaceOverviewResult::failed(workspace.clone(), format!("{error:#}"))
                    }
                };
                (index, result)
            }
        })
        .buffer_unordered(WORKSPACE_OVERVIEW_CONCURRENCY);
    let mut overviews: Vec<_> = std::iter::repeat_with(|| None)
        .take(workspaces.len())
        .collect();
    while let Some((index, overview)) = pending.next().await {
        overviews[index] = Some(overview);
    }
    overviews.into_iter().map(Option::unwrap).collect()
}

#[cfg(test)]
mod tests;
