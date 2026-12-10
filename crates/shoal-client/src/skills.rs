use anyhow::Result;
use shoal_protocol::{protocol::MachineMethod, skills::SkillListing};

use crate::connection::{Daemon, request};

pub async fn list(daemon: &impl Daemon, machine: Option<String>) -> Result<SkillListing> {
    request(daemon, MachineMethod::ListSkills { machine }).await
}
