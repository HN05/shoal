use anyhow::{Context, Result};

use crate::cli::{
    args::integration::LuaPathArgs,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::lua::LuaPath;

impl LeafCommand for LuaPathArgs {
    const PATH: &'static [&'static str] = &["lua", "path"];
    const EFFECT: Effect = Effect::Read;
    type Output = LuaPath;
}

/// Install this release's Lua library, so the directory holds the files of
/// the release that prints it, and print where it is.
pub(in crate::cli::commands) fn path(ctx: &CommandContext<LuaPathArgs>) -> Result<i32> {
    let state = &ctx.paths.state;
    let path = shoal_core::lua::install(state)
        .with_context(|| format!("install the Lua library under {}", state.display()))?;
    let package_path = shoal_core::lua::package_path(&path);
    ctx.show(LuaPath { path, package_path }, |shown| {
        outln!("{}", shown.path.display());
    })?;
    Ok(0)
}
