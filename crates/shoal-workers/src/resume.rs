pub mod commands;
pub mod launch;
pub mod permissions;
mod picker;
pub mod space;
pub mod stale;
pub mod stopped;

use anyhow::Result;
use shoal_core::execution::recovery::SavedSession;

use crate::{client::output::batch::Failure, model::Space};

pub trait Resuming: Sync {
    fn pick_agent(&self, agents: &[SavedSession], labels: &[String]) -> Result<SavedSession>;

    /// No agent receives them.
    fn stopped_commands(&self, space: &Space, commands: &[Vec<String>]);

    /// The resume reports it as the returned failure while it goes on with the
    /// others.
    fn failed(&self, space: &str, error: &anyhow::Error) -> Failure;
}
