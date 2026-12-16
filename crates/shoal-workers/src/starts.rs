//! Carrying out a start the daemon recorded, in the process that runs its
//! agent. What the process reports its own way is its [`Starting`]
//! frontend.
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

/// What a process that carries out a start does its own way, besides
/// following preparations as its [`Frontend`] does.
pub trait Starting: Frontend + Report<Started> {
    /// What hosting reads of the process.
    fn caller(&self) -> Caller<'_>;

    /// Show `workspace`, which its preparation readied, as created, or as
    /// opened when it was `reused`.
    fn prepared(&self, workspace: &Workspace, reused: bool) -> Result<()>;

    /// Tell a user that the shell that started the process cannot follow
    /// it into a workspace without Shoal's shell integration.
    fn not_integrated(&self);
}
