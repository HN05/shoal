use anyhow::{Result, ensure};
use shoal_workers::{
    following::Display,
    preparation::{self, FailedSetup, Frontend, Settling},
};

use crate::{
    cli::{
        args::workspace::SetupArgs,
        context::{CommandContext, Context},
        leaf::{Effect, LeafCommand},
        output::{Palette, Style},
        ui::{self, Acting},
    },
    model::Workspace,
    protocol::operations::{OperationSpec, Preparation},
    state::WorkspaceState,
};
use shoal_protocol::hub::MachineSelector;
use shoal_protocol::model::WorktreeSelector;
use shoal_protocol::space_names::SpaceSelector;

impl LeafCommand for SetupArgs {
    const PATH: &'static [&'static str] = &["setup"];
    const EFFECT: Effect = Effect::Action;
    type Output = Workspace;
}

pub(in crate::cli::commands) async fn setup(
    ctx: &CommandContext<SetupArgs>,
    workspace: Option<SpaceSelector>,
) -> Result<i32> {
    let workspace =
        ui::select_worktree(ctx, workspace, &setting_up(false), Some("Run setup")).await?;
    let inspection = crate::client::workspaces::inspect(workspace.clone())
        .send(&ctx.paths)
        .await?;
    let set_up =
        preparation::setup_workspace(&ctx.paths, &**ctx, &inspection.workspace, true).await?;
    let Some(set_up) = set_up else {
        return Ok(1);
    };
    let workspace = set_up.finish(&ctx.paths, &**ctx).await?;
    ctx.emit_styled(
        Style::Success,
        &format!("Set up {}", workspace.name),
        workspace,
    )?;
    Ok(0)
}

/// Set up the worktree `worktree` names, which `machine`, else this
/// machine, numbered, as the space the daemon picks reaches it.
pub(in crate::cli::commands) async fn setup_worktree(
    ctx: &CommandContext<SetupArgs>,
    worktree: WorktreeSelector,
    machine: Option<MachineSelector>,
) -> Result<i32> {
    let machine = super::listing_machine::select_online(ctx, machine).await?;
    let set_up = preparation::setup_worktree(&ctx.paths, &**ctx, worktree, machine, true);
    let set_up = set_up.await?;
    let Some(set_up) = set_up else {
        return Ok(1);
    };
    let workspace = set_up.finish(&ctx.paths, &**ctx).await?;
    let number = workspace.repository.worktree.number;
    ctx.emit_styled(
        Style::Success,
        &format!("Set up worktree w{number}"),
        workspace,
    )?;
    Ok(0)
}

/// Accept a failed setup as it is: mark the workspace ready once its
/// worktree verifies and no setup process remains.
pub(in crate::cli::commands) async fn skip_setup(
    ctx: &CommandContext<SetupArgs>,
    workspace: Option<SpaceSelector>,
) -> Result<i32> {
    let workspace =
        ui::select_worktree(ctx, workspace, &setting_up(true), Some("Skip setup")).await?;
    let workspace = crate::client::workspaces::inspect(workspace.clone())
        .send(&ctx.paths)
        .await?
        .workspace;
    ensure!(
        workspace.state == WorkspaceState::Failed,
        "{} is {}; only a failed setup can be skipped",
        workspace.name,
        workspace.state
    );
    preparation::ignore_failure(&ctx.paths, &workspace).await?;
    let workspace = crate::client::workspaces::inspect(SpaceSelector::id(&workspace.id))
        .send(&ctx.paths)
        .await?
        .workspace;
    preparation::run_post_setup(&ctx.paths, &**ctx, &workspace).await?;
    ctx.emit_styled(
        Style::Success,
        &format!("Skipped setup of {}", workspace.name),
        workspace,
    )?;
    Ok(0)
}

/// With `skip`, only the post-setup hook runs, which accepts a failed setup.
pub(super) fn setting_up(skip: bool) -> Acting {
    preparing(Preparation {
        setup: !skip,
        post_setup: true,
        ..Default::default()
    })
}

fn preparing(steps: Preparation) -> Acting {
    Acting::request(move |workspace| {
        let spec = OperationSpec::Prepare {
            worktree: None,
            workspace,
            steps: steps.clone(),
        };
        crate::client::operations::start_request(spec, None)
    })
}

impl Frontend for Context {
    fn json(&self) -> bool {
        self.json
    }

    fn env(&self) -> &crate::env::Environment {
        &self.env
    }

    fn display(&self) -> impl Display {
        super::operations::steps(self)
    }

    fn settle(&self, failed: &FailedSetup<'_>) -> Result<Option<Settling>> {
        if !self.interactive() {
            return Ok(None);
        }
        let heading = match failed.ran {
            true => "Setup failed",
            false => "Setup did not start",
        };
        eprintln!(
            "{} for {}: {}",
            Palette::stderr(self.json).paint(Style::Error, heading),
            failed.workspace.name,
            failed.error
        );
        Ok(Some(match ui::setup_failure_choice(failed.ran)? {
            Settling::Delete if !deletes(self, failed)? => Settling::Cancel,
            settling => settling,
        }))
    }

    fn unverified(&self, message: String) -> Result<()> {
        ensure!(self.interactive(), "{message}");
        eprintln!(
            "{}",
            Palette::stderr(self.json).paint(Style::Warning, message)
        );
        Ok(())
    }
}

/// A typed context follows preparations as its command's context does.
impl<C> Frontend for CommandContext<C> {
    fn json(&self) -> bool {
        (**self).json()
    }

    fn env(&self) -> &crate::env::Environment {
        (**self).env()
    }

    fn display(&self) -> impl Display {
        (**self).display()
    }

    fn settle(&self, failed: &FailedSetup<'_>) -> Result<Option<Settling>> {
        (**self).settle(failed)
    }

    fn unverified(&self, message: String) -> Result<()> {
        (**self).unverified(message)
    }
}

fn deletes(ctx: &Context, failed: &FailedSetup<'_>) -> Result<bool> {
    let workspace = failed.workspace;
    let on = (failed.machine).map_or_else(String::new, |machine| format!(" on {}", machine.name));
    ui::confirm(
        ctx,
        &format!(
            "Delete workspace {} at {}{on} (including setup changes)?",
            workspace.name,
            workspace.path.display(),
        ),
        "--yes",
    )
}
