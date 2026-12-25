//! The processes whose use a space holds. Those carrying its identity are
//! its own, along with every process they started, even one that cleared its
//! environment or that launchd adopted: a test's daemon holds the memory of
//! the space whose test started it. A process carrying another space's
//! identity belongs to that space, and an owner an inventory cannot tell stays
//! unknown. A terminal server serves several spaces, so neither it nor what it
//! runs belongs to one by descent.
//!
//! Only usage counts members. Stopping a space's processes still goes by
//! [what belongs to it](super::spaces).
use super::{
    Identity, Inventories, MAX_ANCESTRY, alive,
    attribution::Inventory,
    marks::Marker,
    owners::{self, Owners, Recalled},
    platform::executable,
    serves_terminals,
};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use std::collections::{HashMap, HashSet};

impl Recalled for SpaceId {}

impl Inventories {
    /// Live same-user processes whose use one of the spaces `ids` holds,
    /// each paired with that space.
    pub async fn scan_workspaces(&self, ids: HashSet<SpaceId>) -> Result<Vec<(SpaceId, Identity)>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let spaces = self.spaces();
        self.inventory(move |inventory| {
            let members = inventory.members(&ids, &spaces, |pid| {
                executable(pid).is_some_and(|program| serves_terminals(&program))
            });
            let mut live = Vec::new();
            for (pid, space) in members {
                let identity = &inventory.observed[&pid].lineage.identity;
                if alive(identity)? {
                    live.push((space, identity.clone()));
                }
            }
            Ok(live)
        })
        .await
    }
}

/// What a process's own environment, or a hidden one's ancestry, tells.
enum Carries {
    Space(SpaceId),
    /// None of the spaces' identities, so its parent tells.
    Nothing,
    /// Its owner cannot be told, so neither can that of what it started.
    Unknown,
    /// A setuid program, whose parent tells.
    Elevated,
}

impl Inventory<'_> {
    /// The space each observed process this user runs is a member of, which
    /// later inventories remember for it.
    pub(super) fn members(
        &self,
        ids: &HashSet<SpaceId>,
        remembered: &Owners<SpaceId>,
        serves_terminals: impl Fn(u32) -> bool,
    ) -> HashMap<u32, SpaceId> {
        let told = self.attribute_all();
        let mut walk = Walk {
            inventory: self,
            told: &told,
            ids,
            remembered,
            serves_terminals,
            found: HashMap::new(),
        };
        let members: HashMap<u32, SpaceId> = (told.keys())
            .filter_map(|pid| Some((*pid, walk.member(*pid)?)))
            .collect();
        let found = (members.iter())
            .filter_map(|(pid, space)| Some((self.observed[pid].lineage.unique?, space.clone())))
            .collect();
        remembered.update(found, &self.named());
        members
    }
}

struct Walk<'a, 'b, F> {
    inventory: &'b Inventory<'a>,
    told: &'b HashMap<u32, Result<owners::Evidence, Identity>>,
    ids: &'b HashSet<SpaceId>,
    remembered: &'b Owners<SpaceId>,
    serves_terminals: F,
    found: HashMap<u32, Option<SpaceId>>,
}

impl<F: Fn(u32) -> bool> Walk<'_, '_, F> {
    /// The space `pid` is a member of, from the nearest ancestor that tells.
    fn member(&mut self, pid: u32) -> Option<SpaceId> {
        let mut chain = Vec::new();
        let mut current = pid;
        let space = loop {
            if let Some(found) = self.found.get(&current) {
                break found.clone();
            }
            let Some(process) = self.inventory.observed.get(&current) else {
                break None;
            };
            chain.push(current);
            match self.carried(current) {
                Carries::Space(space) => break Some(space),
                Carries::Unknown => break None,
                Carries::Nothing | Carries::Elevated => {}
            }
            let lineage = &process.lineage;
            let parent = (self.inventory.observed.get(&lineage.parent_pid))
                .filter(|parent| lineage.parent_pid > 1 && lineage.forked_from(&parent.lineage));
            if parent.is_none() {
                break self.remembered(lineage);
            }
            if chain.len() > MAX_ANCESTRY {
                break None;
            }
            current = lineage.parent_pid;
        };
        // What a terminal server runs is no member by descent, nor is the
        // server itself.
        let served = chain.iter().rposition(|pid| {
            space.is_some() && !self.marked(*pid) && (self.serves_terminals)(*pid)
        });
        for (index, pid) in chain.into_iter().enumerate() {
            let member = match served {
                Some(server) if index <= server => None,
                _ => space.clone(),
            };
            self.found.insert(pid, member);
        }
        self.found[&pid].clone()
    }

    /// What earlier inventories found the adopted process `lineage`, or its
    /// exited parent, a member of.
    fn remembered(&self, lineage: &super::Lineage) -> Option<SpaceId> {
        [lineage.unique, lineage.parent]
            .into_iter()
            .flatten()
            .find_map(|unique| self.remembered.recall(unique))
            .filter(|space| self.ids.contains(space))
    }

    fn carried(&self, pid: u32) -> Carries {
        match self.told.get(&pid) {
            None => Carries::Elevated,
            Some(Err(_)) => Carries::Unknown,
            Some(Ok(evidence)) => match &evidence.told {
                owners::Told::Owner(marks) => marks
                    .get(Marker::Space)
                    .and_then(|space| self.ids.get(space))
                    .map_or(Carries::Nothing, |space| Carries::Space(space.clone())),
                owners::Told::NoExecution => Carries::Nothing,
            },
        }
    }

    fn marked(&self, pid: u32) -> bool {
        matches!(self.carried(pid), Carries::Space(_))
    }
}

#[cfg(test)]
mod tests;
