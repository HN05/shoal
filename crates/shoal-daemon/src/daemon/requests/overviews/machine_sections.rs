use anyhow::{Context as _, Result, bail};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::Member;
use shoal_protocol::log::LogFilter;
use shoal_protocol::protocol::{
    Body, ConfigMethod, ConfigTarget, HubMethod, OverviewMethod, QueueMethod, SpaceMethod,
};
use shoal_protocol::refusal::{Reason, Refusal};
use shoal_protocol::sections::{Content, MachineLeases, MachineUsage, Services};
use shoal_selectors::{LeaseKind, Section};

use super::super::super::{Manager, scope::Caller};
use super::catalog_sections::history;
use super::lease_sections::LeaseReads;
use super::space_elsewhere::shown_machine;
use super::{SectionPage, config_files, confined};
use crate::protocol::Operation;

/// How many log entries a section shows unless asked for more.
const LOG_ENTRIES: u32 = 20;

/// The reads of a machine's sections. Its usage comes from the hub; the
/// rest only this machine reads of itself.
pub(super) struct MachineReads<'a> {
    manager: &'a Manager,
    caller: &'a Caller,
    id: MemberId,
}

impl<'a> MachineReads<'a> {
    pub(super) fn new(manager: &'a Manager, caller: &'a Caller, id: MemberId) -> Self {
        Self {
            manager,
            caller,
            id,
        }
    }

    pub(super) async fn section(&self, section: Section, page: &SectionPage) -> Result<Content> {
        let manager = self.manager;
        match section {
            Section::Usage => {
                confined(manager, self.caller, HubMethod::HubMembers).await?;
                self.usage().await
            }
            Section::Queue => {
                self.ensure_here(section).await?;
                confined(manager, self.caller, QueueMethod::ListQueue).await?;
                Ok(Content::Queue {
                    entries: manager.coordination.listed_queue(manager).await?,
                })
            }
            Section::Leases
            | Section::Ports
            | Section::Sims
            | Section::Containers
            | Section::Resources
            | Section::Repos
            | Section::Secrets => {
                let leases = self.leases(LeaseKind::of(section), page.services).await?;
                Ok(Content::MachineLeases(Box::new(leases)))
            }
            Section::History => {
                self.ensure_here(section).await?;
                history(manager, self.caller, None, page).await
            }
            Section::Log => {
                self.ensure_here(section).await?;
                let limit = page.limit.unwrap_or(LOG_ENTRIES);
                let method = SpaceMethod::SpaceLog {
                    space: None,
                    filter: LogFilter::Entries,
                    limit,
                };
                confined(manager, self.caller, method).await?;
                Ok(Content::Log {
                    entries: manager.log(None, LogFilter::Entries, limit).await?,
                })
            }
            Section::Config => {
                self.ensure_here(section).await?;
                let method = ConfigMethod::ConfigFiles {
                    target: ConfigTarget::Global,
                };
                confined(manager, self.caller, method).await?;
                Ok(config_files(manager, Default::default()))
            }
            section @ (Section::Progress
            | Section::Blockers
            | Section::Diff
            | Section::Conflicts
            | Section::Edits
            | Section::Checkpoints
            | Section::Files
            | Section::Sessions
            | Section::Permissions
            | Section::Cleanup
            | Section::Branches
            | Section::Commits
            | Section::Jobs
            | Section::Catalog
            | Section::Code) => bail!("a machine holds no {section}"),
        }
    }

    /// What the machine's spaces hold, which another machine reads itself.
    async fn leases(&self, only: Option<LeaseKind>, services: Services) -> Result<MachineLeases> {
        if shoal_resolver::daemon::Machines::here(self.manager).await? == self.id {
            return LeaseReads::new(self.manager, self.caller)
                .machine(only, services)
                .await;
        }
        let machine = self.member().await?;
        if !machine.connected {
            let offline = format!("{} is offline", shown_machine(&machine));
            return Err(Refusal::new(Reason::MachineUnreachable, offline).into());
        }
        let method = Operation::Overview(OverviewMethod::ReadMachineLeases { only, services });
        let asked = (self.manager.hub).ask_machine(self.manager, &machine, method, self.caller);
        let answer = (asked.await)
            .with_context(|| format!("{} could not read its leases", shown_machine(&machine)))?;
        let Body::Section(content) = answer else {
            bail!("the read of leases answered without a section");
        };
        let section = content.section();
        let Content::MachineLeases(leases) = *content else {
            bail!("the read of leases answered with {section}");
        };
        Ok(*leases)
    }

    async fn member(&self) -> Result<Member> {
        let machines = self.manager.hub.selectable_machines(self.manager).await?;
        (machines.into_iter())
            .find(|machine| machine.id == self.id)
            .with_context(|| format!("machine {} is gone", self.id))
    }

    /// Refuses a section of another machine, whose records this machine
    /// does not keep.
    async fn ensure_here(&self, section: Section) -> Result<()> {
        let here = shoal_resolver::daemon::Machines::here(self.manager).await?;
        if here != self.id {
            bail!("this machine reads the {section} of no other machine");
        }
        Ok(())
    }

    async fn usage(&self) -> Result<Content> {
        let machine = self.member().await?;
        let capacity = match machine.is_alone() {
            true => Some(self.manager.agents.queue_room(self.manager).await?),
            false => machine.capacity,
        };
        Ok(Content::MachineUsage(Box::new(MachineUsage {
            online: machine.connected,
            capacity,
        })))
    }
}
