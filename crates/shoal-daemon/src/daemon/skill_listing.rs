use anyhow::{Context as _, Result};
use shoal_protocol::{
    protocol::{MachineMethod, Operation},
    skills::SkillListing,
};

use super::{Manager, scope::Caller};

impl Manager {
    pub(super) async fn skill_listing(
        &self,
        caller: &Caller,
        machine: Option<&str>,
    ) -> Result<SkillListing> {
        let Some(machine) = self.hub.other_machine(self, machine).await? else {
            return self.skills.list().await;
        };
        let method = MachineMethod::ListSkills { machine: None };
        let asked = self
            .hub
            .ask_machine(self, &machine, Operation::Machine(method), caller);
        let body = (asked.await)
            .with_context(|| format!("list the skills of machine {}", machine.name))?;
        SkillListing::try_from(body)
    }
}
