//! Reports under the [Program Resume Protocol], OSC 7577, which tell a
//! terminal that restores its places after a restart what to run in each.
//! Shoal reports only in blocks of its dedicated Rex server, whose
//! configuration trusts the one command it reports.
//!
//! [Program Resume Protocol]: https://www.superlogical.com/rex/docs/build/program-resume
use std::{ffi::OsString, path::Path};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use sha2::{Digest as _, Sha256};
use shoal_ids::execution_ids::ExecutionId;

use crate::{
    env::Environment,
    sessions::{Origin, rex::Rex},
};

/// The variable through which a terminal tells the first process of each
/// place the secret its reports carry.
pub const TOKEN: &str = "OSC7577_TOKEN";

/// The process that reports, whose life its report lasts.
pub struct Owner<'a> {
    pub pid: u32,
    /// Unix seconds when it reports.
    pub time: i64,
    /// The directory the command resumes in.
    pub cwd: &'a Path,
}

/// The report, by `owner`, that has the place of the process that inherited
/// `env` resume the agent of `execution` there, as [`reporting_token`]
/// allows; none where the command is not UTF-8.
pub fn resume_here(
    state: &Path,
    env: &Environment,
    execution: &ExecutionId,
    owner: &Owner<'_>,
) -> Option<String> {
    let origin = crate::current_origin(env);
    let token = reporting_token(state, origin.as_ref(), env.nonempty(TOKEN))?;
    let argv = shoal_core::workers::resume_here_command(state, execution);
    report(token, owner, &argv)
}

/// The `token` a process in `place` reports with: only in a block of the
/// dedicated server of `state`, never in a zmx session nested in the
/// block, whose processes Rex does not run, nor in another server's.
fn reporting_token<'a>(
    state: &Path,
    place: Option<&Origin>,
    token: Option<&'a str>,
) -> Option<&'a str> {
    let place = place.filter(|place| place.nested.is_none())?;
    (Rex::managed_state(&place.data) == Some(state)).then_some(token?)
}

/// The escape sequence of `owner`'s report of `argv`, which `token`
/// authenticates.
fn report(token: &str, owner: &Owner<'_>, argv: &[OsString]) -> Option<String> {
    let encode = |text: &std::ffi::OsStr| Some(BASE64.encode(text.to_str()?));
    let argv = (argv.iter())
        .map(|word| encode(word))
        .collect::<Option<Vec<_>>>()?;
    let body = format!(
        "pid={}:time={}:argv={}:cwd={}",
        owner.pid,
        owner.time,
        argv.join(","),
        encode(owner.cwd.as_os_str())?
    );
    let mac = hex::encode(Sha256::digest(format!("{body}:{token}")));
    Some(format!("\x1b]7577;{body}:mac={mac}\x1b\\"))
}

#[cfg(test)]
mod tests;
