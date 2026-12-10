//! The spaces, machines and repositories a caller reads, which most steps
//! walk without asking anything more.
use shoal_forge_types::items::{link::LinkKind, reference::ItemRef};
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryNumber;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::entities::Entity;
use shoal_protocol::model::Relation;
use shoal_selectors::{Filter, RepositoryItem, Selector};

use super::states;
use crate::daemon::{FoundMachine, FoundRepository, RegisteredRepository, SpaceFacts};

/// An entity a set holds, by its whole selector, with the filters it
/// matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub selector: Selector,
    pub entity: Entity,
    pub holds: Vec<Filter>,
}

pub(crate) struct Graph {
    /// This machine's ID at the hub; none on a machine in no hub.
    pub here: Option<MemberId>,
    pub spaces: Vec<SpaceFacts>,
    pub machines: Vec<FoundMachine>,
    pub repositories: Vec<RegisteredRepository>,
    /// What the graph lacks, such as the other machines' spaces while the
    /// hub cannot be asked.
    pub partial: Vec<String>,
}

impl Graph {
    pub fn space(&self, id: &SpaceId) -> Option<&SpaceFacts> {
        self.spaces.iter().find(|space| &space.id == id)
    }

    pub fn numbered_space(&self, number: SpaceNumber) -> Option<&SpaceFacts> {
        self.spaces.iter().find(|space| space.number == number)
    }

    pub fn children(&self, id: &SpaceId) -> Vec<&SpaceFacts> {
        let below = |space: &&SpaceFacts| space.parent.as_ref() == Some(id);
        self.spaces.iter().filter(below).collect()
    }

    pub fn on_machine(&self, id: &MemberId) -> Vec<&SpaceFacts> {
        let on = |space: &&SpaceFacts| space.machine.as_ref() == Some(id);
        self.spaces.iter().filter(on).collect()
    }

    pub fn in_repository(&self, number: RepositoryNumber) -> Vec<&SpaceFacts> {
        let of = |space: &&SpaceFacts| space.repository == Some(number);
        self.spaces.iter().filter(of).collect()
    }

    /// The spaces whose own work `url` is: those that link it as assigned
    /// or opened.
    pub fn owning(&self, url: &ItemRef) -> Vec<&SpaceFacts> {
        let owns = |space: &&SpaceFacts| {
            (space.links.iter())
                .any(|(relation, item)| item == url && *relation != Relation::Related)
        };
        self.spaces.iter().filter(owns).collect()
    }

    /// The workspaces of the repository `number` on `branch`.
    pub fn on_branch(&self, number: RepositoryNumber, branch: &str) -> Vec<&SpaceFacts> {
        let on = |space: &&SpaceFacts| {
            space.repository == Some(number) && space.branch.as_deref() == Some(branch)
        };
        self.spaces.iter().filter(on).collect()
    }

    pub fn machine(&self, id: &MemberId) -> Option<&FoundMachine> {
        self.machines.iter().find(|machine| &machine.id == id)
    }

    pub fn repository(&self, number: RepositoryNumber) -> Option<&RegisteredRepository> {
        (self.repositories.iter()).find(|registered| registered.repository.number == number)
    }

    pub fn registered_on(&self, id: &MemberId) -> Vec<&RegisteredRepository> {
        let on = |registered: &&RegisteredRepository| registered.machines.contains(id);
        self.repositories.iter().filter(on).collect()
    }

    /// The registered repository whose forge numbers `url`.
    pub fn repository_of(&self, url: &ItemRef) -> Option<RepositoryNumber> {
        let origin = |registered: &&RegisteredRepository| {
            (registered.origin.as_deref()).is_some_and(|origin| url.in_remote(origin))
        };
        let found = self.repositories.iter().find(origin)?;
        Some(found.repository.number)
    }

    /// The items of `kind` that `spaces` link, each once, in their order.
    pub fn linked(&self, spaces: &[&SpaceFacts], kind: LinkKind) -> Vec<ItemRef> {
        let mut linked: Vec<ItemRef> = Vec::new();
        let items = spaces.iter().flat_map(|space| &space.links);
        for (_, item) in items.filter(|(_, item)| item.kind() == kind) {
            if !linked.contains(item) {
                linked.push(item.clone());
            }
        }
        linked
    }

    /// The machines `spaces` run on, each once.
    pub fn machines_of(&self, spaces: &[&SpaceFacts]) -> Vec<Candidate> {
        let mut found: Vec<Candidate> = Vec::new();
        for machine in (spaces.iter()).filter_map(|space| self.machine(space.machine.as_ref()?)) {
            let candidate = machine_candidate(machine);
            if !found.contains(&candidate) {
                found.push(candidate);
            }
        }
        found
    }
}

pub(crate) fn space_candidate(space: &SpaceFacts) -> Candidate {
    Candidate {
        selector: Selector::Space(space.number),
        entity: Entity::Space {
            id: space.id.clone(),
            name: space.name.clone(),
        },
        holds: states::of_space(space.state.as_ref(), space.status),
    }
}

pub(crate) fn spaces(spaces: Vec<&SpaceFacts>) -> Vec<Candidate> {
    spaces.into_iter().map(space_candidate).collect()
}

pub(crate) fn machine_candidate(machine: &FoundMachine) -> Candidate {
    Candidate {
        selector: Selector::Machine(machine.number),
        entity: Entity::Machine {
            id: machine.id.clone(),
            name: machine.name.clone(),
        },
        holds: vec![states::of_machine(machine.online)],
    }
}

pub(crate) fn repository_candidate(repository: &FoundRepository) -> Candidate {
    Candidate {
        selector: Selector::Repository(repository.number),
        entity: Entity::Repository {
            id: repository.id.clone(),
            name: repository.name.clone(),
        },
        holds: Vec::new(),
    }
}

/// The issue, PR or CI run `url` of the repository `repository`.
pub(crate) fn item_candidate(
    repository: RepositoryNumber,
    url: ItemRef,
    holds: Vec<Filter>,
) -> Candidate {
    let item = RepositoryItem {
        repository: Some(repository),
        number: url.number().get(),
    };
    let selector = match url.kind() {
        LinkKind::Issue => Selector::Issue(item),
        LinkKind::Pr => Selector::Pr(item),
        LinkKind::Ci => Selector::Ci(item),
    };
    Candidate {
        selector,
        entity: Entity::Item { url },
        holds,
    }
}
