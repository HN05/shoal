use anyhow::Result;

use crate::cli::{
    args::integration::PythonPathArgs,
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::python::PythonPath;

impl LeafCommand for PythonPathArgs {
    const PATH: &'static [&'static str] = &["python", "path"];
    const EFFECT: Effect = Effect::Read;
    type Output = PythonPath;
}

pub(in crate::cli::commands) fn path(ctx: &CommandContext<PythonPathArgs>) -> Result<i32> {
    let path = shoal_core::python::directory(&ctx.paths.state);
    ctx.show(PythonPath { path }, |shown| {
        outln!("{}", shown.path.display());
    })?;
    Ok(0)
}
