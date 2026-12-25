use anyhow::Result;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::{
    Location, MachineSelector, SelectedMachine,
    directory::{HubView, Listed},
};

/// The machine whose spaces and queued agents a list keeps.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::cli::commands) enum MachineFilter {
    Every,
    Here,
    Other(MemberId),
}

impl MachineFilter {
    /// The machine `selector` names among those of `view`, the network this
    /// machine joined, as `shoal network ls` lists them.
    pub(in crate::cli::commands) fn resolve(
        selector: Option<&MachineSelector>,
        view: &HubView,
    ) -> Result<Self> {
        let named = match selector {
            None => return Ok(Self::Every),
            Some(MachineSelector::This) => return Ok(Self::Here),
            Some(MachineSelector::Named(named)) => named,
        };
        let member = (view.directory)
            .named_machine(named)
            .map_err(anyhow::Error::msg)?;
        Ok(match member.id == view.machine {
            true => Self::Here,
            false => Self::Other(member.id.clone()),
        })
    }

    /// The machine the daemon selected, which alone tells a machine in no
    /// network from one whose hub it cannot ask.
    pub(in crate::cli::commands) fn selected(selected: Option<&SelectedMachine>) -> Self {
        match selected.map(|machine| &machine.location) {
            None => Self::Every,
            Some(Location::Here) => Self::Here,
            Some(Location::Other(id)) => Self::Other(id.clone()),
        }
    }

    pub(in crate::cli::commands) fn keeps_here(&self) -> bool {
        matches!(self, Self::Every | Self::Here)
    }

    /// A space another machine runs, or one that waits in the hub's pool,
    /// which no machine runs yet.
    pub(in crate::cli::commands) fn keeps_remote(&self, remote: &Listed) -> bool {
        match self {
            Self::Every => true,
            Self::Here => false,
            Self::Other(machine) => !remote.space.pooled && &remote.machine == machine,
        }
    }
}

#[cfg(test)]
mod tests;
