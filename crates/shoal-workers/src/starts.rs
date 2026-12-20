mod in_space;
mod placed;
mod prepared;
mod run;

use anyhow::Result;

pub use placed::{Attach, Placed, execute_place, run};
pub use prepared::{enter_workspace, finish_workspace, follow_preparation, shell_in, unprepared};
pub use run::{first_issue_subject, issue_subject, run_entry};

use crate::{
    caller::Caller, client::output::starts::Started, model::Workspace, preparation::Frontend,
    report::Report,
};

pub trait Starting: Frontend + Report<Started> {
    fn caller(&self) -> Caller<'_>;

    fn prepared(&self, workspace: &Workspace, reused: bool) -> Result<()>;

    fn not_integrated(&self);
}
