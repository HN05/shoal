//! The agent's place asks a terminal that restores it after a restart to
//! resume Shoal there, which carries out the agent's restore in that place.
//! [`docs/design/terminals.md`](../../../../docs/design/terminals.md#restored-blocks)
//! says how.
use std::io::Write as _;

use crate::{env::Environment, model::ExecutionPlan, paths::Paths};
use shoal_terminal::resume_reports::{self, Owner};

/// Report the resume command of `plan`'s execution to the terminal, before
/// the agent draws on it, so that a report never splits its output.
pub(super) fn report((paths, env): (&Paths, &Environment), plan: &ExecutionPlan) {
    let owner = Owner {
        pid: std::process::id(),
        time: shoal_protocol::time::UnixTime::now().seconds(),
        cwd: &plan.space.path,
    };
    let Some(report) = resume_reports::resume_here(&paths.state, env, &plan.id, &owner) else {
        return;
    };
    if let Some(mut terminal) = super::program_status::controlling_terminal() {
        let _ = terminal.write_all(report.as_bytes());
    }
}
