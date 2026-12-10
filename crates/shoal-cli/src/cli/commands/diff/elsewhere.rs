//! `shoal diff` of a workspace on another joined machine: that machine's Git
//! writes the diff, and this one's decides its colour and pager.
use std::path::Path;

use anyhow::{Context as _, Result};
use shoal_protocol::{diffs::DiffDisplay, space_names::SpaceSelector};

use super::output;
use crate::cli::context::Context;
use shoal_git as git;

pub(super) async fn diff(ctx: &Context, workspace: SpaceSelector) -> Result<i32> {
    let here = std::env::current_dir().context("read the current directory")?;
    let terminal = output::to_terminal(ctx);
    let display = display(&here, terminal).await?;
    let diff = crate::client::diffs::diff(&ctx.paths, workspace, display).await?;
    output::write(ctx, &here, terminal, diff).await
}

async fn display(here: &Path, terminal: bool) -> Result<DiffDisplay> {
    let columns = match terminal {
        true => shoal_core::execution::terminal_width(std::io::stdout()),
        false => None,
    };
    Ok(DiffDisplay {
        color: git::display::colors_diff(here, terminal).await?,
        columns: columns.map(|columns| u16::try_from(columns).unwrap_or(u16::MAX)),
        patch: false,
    })
}
