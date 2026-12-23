use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{Member, directory::Directory};

use crate::{Hub, daemon::Daemon, tree::chain_from};

impl Hub {
    /// The other machines that run a space at or below `id`, hidden ones
    /// included, as the hub lists them now. Fails while the hub cannot be
    /// asked, since the tree this machine last learned may lack a space.
    pub async fn machines_below(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Vec<Member>> {
        Ok(match self.hub_directory(daemon).await? {
            Some((here, directory)) => machines_below(&directory, &here, id),
            None => Vec::new(),
        })
    }
}

fn machines_below(directory: &Directory, here: &MemberId, id: &SpaceId) -> Vec<Member> {
    let below: HashSet<&MemberId> = (directory.tree_spaces())
        .filter(|listed| &listed.machine != here)
        .filter(|listed| chain_from(directory, listed.space.id.clone()).contains(id))
        .map(|listed| &listed.machine)
        .collect();
    (directory.machines.iter())
        .filter(|member| below.contains(&member.id))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests;
