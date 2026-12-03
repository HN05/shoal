//! Listing this machine's content sources and installed skills.
use anyhow::Result;
use shoal_protocol::{protocol::MachineMethod, skills::SkillListing};

use crate::connection::{Daemon, request};

/// The content sources of this machine and the skills in its AI tools'
/// skill directories, each with its origin.
pub async fn list(daemon: &impl Daemon) -> Result<SkillListing> {
    request(daemon, MachineMethod::ListSkills).await
}
