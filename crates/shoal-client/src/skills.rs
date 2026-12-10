use anyhow::Result;
use shoal_protocol::{
    protocol::MachineMethod,
    skills::{SkillChange, SkillChangeOutcome, SkillListing},
};

use crate::connection::{Daemon, request};

pub async fn list(daemon: &impl Daemon, machine: Option<String>) -> Result<SkillListing> {
    request(daemon, MachineMethod::ListSkills { machine }).await
}

/// Add a skill to a skill source or remove one, or what the daemon asks
/// first, such as which source to change.
pub async fn change(daemon: &impl Daemon, change: SkillChange) -> Result<SkillChangeOutcome> {
    request(daemon, MachineMethod::ChangeSkill(change)).await
}
