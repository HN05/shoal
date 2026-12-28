use anyhow::{Context as _, Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::Member;
use shoal_protocol::refusal::{Reason, Refusal};
use shoal_protocol::sections::{Content, SectionSummary, SpaceFields, SpaceSections};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Kind, Section, Selector};

use super::super::super::{Manager, scope::Caller};
use super::{SectionPage, unread};
use crate::protocol::{Body, Operation, OverviewMethod};

/// The reads of the sections of a space another machine runs, which that
/// machine answers as it answers its own callers' reads.
pub(super) struct SpaceElsewhere<'a> {
    manager: &'a Manager,
    caller: &'a Caller,
    id: SpaceId,
    /// The space as the caller named it, such as `s12`.
    shown: Selector,
    machine: Result<Box<Member>, Unreached>,
}

impl<'a> SpaceElsewhere<'a> {
    /// The reads of the space `id`, which `shown` names, from the machine
    /// the hub lists it on.
    pub(super) async fn locate(
        manager: &'a Manager,
        caller: &'a Caller,
        id: SpaceId,
        shown: Selector,
    ) -> Self {
        let space = SpaceSelector::id(&id);
        let listed = manager.hub.machine_of(manager, &space).await;
        Self {
            manager,
            caller,
            id,
            shown,
            machine: reached(listed.map(|listed| listed.map(|(machine, _)| machine))),
        }
    }

    pub(super) async fn section(&self, section: Section, page: &SectionPage) -> Result<Content> {
        let machine = self.machine()?;
        let method = section_read(&self.id, section, page);
        let shown = format!("{}/{section}", self.shown);
        let Body::Section(content) = self.ask(machine, method, &shown).await? else {
            bail!(
                "{} answered a read of {shown} with another answer",
                shown_machine(machine)
            );
        };
        Ok(*content)
    }

    /// The space's own fields and what an overview says of each section,
    /// or why its machine read none of them.
    pub(super) async fn every_section(&self) -> (Option<SpaceFields>, Vec<SectionSummary>) {
        match self.read_every().await {
            Ok(read) => (read.fields.map(|fields| *fields), read.sections),
            Err(error) => (None, unread(Section::of(Kind::Space), &error)),
        }
    }

    async fn read_every(&self) -> Result<SpaceSections> {
        let machine = self.machine()?;
        let method = OverviewMethod::ReadSpaceSections {
            space: self.id.clone(),
        };
        let shown = format!("the sections of {}", self.shown);
        let Body::SpaceSections(sections) = self.ask(machine, method, &shown).await? else {
            bail!(
                "{} answered a read of {shown} with another answer",
                shown_machine(machine)
            );
        };
        Ok(*sections)
    }

    fn machine(&self) -> Result<&Member> {
        match &self.machine {
            Ok(machine) => Ok(machine),
            Err(unreached) => Err(unreached.refusal(self.shown).into()),
        }
    }

    async fn ask(&self, machine: &Member, method: OverviewMethod, shown: &str) -> Result<Body> {
        let operation = Operation::Overview(method);
        let asked = self
            .manager
            .hub
            .ask_machine(self.manager, machine, operation, self.caller);
        (asked.await).with_context(|| format!("{} could not read {shown}", shown_machine(machine)))
    }
}

/// Why a space this machine does not run has no machine to read it from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Unreached {
    /// The hub knows its machine, shown as [`shown_machine`] shows it, is
    /// not connected.
    Offline(String),
    /// The hub lists it on no other machine, as once it is removed.
    Unlisted,
    /// The hub could not say where it runs.
    Lookup(String),
}

impl Unreached {
    fn refusal(&self, space: Selector) -> Refusal {
        match self {
            Self::Offline(machine) => Refusal::new(
                Reason::MachineUnreachable,
                format!("{space} runs on {machine}, which is offline"),
            ),
            Self::Unlisted => Refusal::new(
                Reason::NotFound,
                format!("{space} is not on this machine, and the hub lists it on no other"),
            ),
            Self::Lookup(error) => Refusal::new(
                Reason::MachineUnreachable,
                format!("the hub could not say where {space} runs: {error}"),
            ),
        }
    }
}

/// The machine to read a space's sections from, by `listed`, the hub's
/// answer to which machine runs it.
fn reached(listed: Result<Option<Member>>) -> Result<Box<Member>, Unreached> {
    match listed {
        Ok(Some(machine)) if machine.connected => Ok(Box::new(machine)),
        Ok(Some(machine)) => Err(Unreached::Offline(shown_machine(&machine))),
        Ok(None) => Err(Unreached::Unlisted),
        Err(error) => Err(Unreached::Lookup(format!("{error:#}"))),
    }
}

/// A machine by its selector, such as `m3`, or by its name where the hub
/// gave it no number.
pub(super) fn shown_machine(machine: &Member) -> String {
    match machine.number.get() {
        0 => format!("machine {}", machine.name),
        _ => Selector::Machine(machine.number).to_string(),
    }
}

/// The read of `section` for `page` that the machine of `space` answers.
fn section_read(space: &SpaceId, section: Section, page: &SectionPage) -> OverviewMethod {
    OverviewMethod::ReadSpaceSection {
        space: space.clone(),
        section,
        entry: page.entry.clone(),
        limit: page.limit,
        after: page.after.clone(),
        services: page.services,
    }
}

#[cfg(test)]
mod tests;
