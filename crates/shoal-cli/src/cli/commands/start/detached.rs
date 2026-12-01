//! Starts that leave the caller, as scoped callers' and ones without a terminal
//! do unless `--here`. The daemon carries them out, so interrupting the caller
//! leaves their agents running.
use crate::cli::context::Context;

pub(in crate::cli::commands) fn leaves_caller(ctx: &Context, here: bool) -> bool {
    !here && (crate::env::is_scoped() || !ctx.on_terminal())
}
