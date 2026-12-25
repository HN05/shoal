use anyhow::{Context as _, Result, bail};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::log::LogFilter;
use shoal_protocol::protocol::{
    ConfigMethod, ConfigTarget, HubMethod, QueueMethod, SimulatorMethod, SpaceMethod,
};
use shoal_protocol::sections::{Content, MachineLeases, MachineUsage};
use shoal_selectors::Section;

use super::super::super::{Manager, scope::Caller};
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
            Section::Leases => {
                self.ensure_here(section).await?;
                let method = SimulatorMethod::SimOverview { workspace: None };
                // A scoped caller sees only its own workspace's simulators.
                let Operation::Simulator(SimulatorMethod::SimOverview { workspace }) =
                    confined(manager, self.caller, method).await?
                else {
                    bail!("the simulators' read changed its kind");
                };
                let simulators = manager
                    .leases
                    .simulator_overview(manager, workspace.as_ref());
                Ok(Content::MachineLeases(Box::new(MachineLeases {
                    simulators: simulators.await?.simulators,
                })))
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
            | Section::Code) => bail!("a machine holds no {section}"),
        }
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
        let machines = self.manager.hub.selectable_machines(self.manager).await?;
        let machine = (machines.into_iter())
            .find(|machine| machine.id == self.id)
            .with_context(|| format!("machine {} is gone", self.id))?;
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
