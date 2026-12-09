//! What resolving a selector reads of the subsystems that own each kind's
//! records.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::callers::reach::Question;
use shoal_forge_types::items::{link::LinkKind, reference::ItemRef};
use shoal_ids::member_ids::MemberNumber;
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::item_numbers::{ItemKind, ItemNumber};
use shoal_protocol::model::Located;
use shoal_protocol::refusal::Reason;
use shoal_protocol::space_names::SpaceSelector;
use shoal_resolver::daemon::{
    Alerts, Daemon, FoundMachine, FoundRepository, FoundSpace, Machines, NumberedItems, Reach,
    Repositories, Spaces,
};

use super::Manager;

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }
    fn reach(&self) -> &dyn Reach {
        self
    }
    fn machines(&self) -> &dyn Machines {
        self
    }
    fn repositories(&self) -> &dyn Repositories {
        self
    }
    fn numbered_items(&self) -> &dyn NumberedItems {
        self
    }
    fn alerts(&self) -> &dyn Alerts {
        self
    }
}

/// What `found` gave, or none where it refused what it looked for as
/// absent.
fn unless_absent<T>(found: Result<T>) -> Result<Option<T>> {
    match found {
        Ok(found) => Ok(Some(found)),
        Err(error) if Reason::of(&error) == Some(Reason::NotFound) => Ok(None),
        Err(error) => Err(error),
    }
}

/// A space found here or on another machine; one there has no
/// repository of this machine's.
fn found_space(located: Located) -> FoundSpace {
    match located {
        Located::Here(space) => FoundSpace {
            repository: space.repository_id().cloned(),
            id: space.id,
            number: space.number,
            name: space.name,
        },
        Located::Elsewhere { space, .. } => FoundSpace {
            id: space.space.id,
            number: space.space.number,
            name: space.space.name,
            repository: None,
        },
    }
}

impl Manager {
    async fn located_space(&self, selector: SpaceSelector) -> Result<Option<FoundSpace>> {
        let located = unless_absent(self.spaces.space_anywhere(self, &selector).await)?;
        Ok(located.map(found_space))
    }

    async fn found_repository(
        &self,
        selector: shoal_protocol::repository::Selector,
    ) -> Result<Option<FoundRepository>> {
        let repository = unless_absent(self.repositories.repository(selector).await)?;
        Ok(repository.map(|repository| FoundRepository {
            name: repository.display_name().to_owned(),
            id: repository.id,
            number: repository.number,
        }))
    }
}

impl Spaces for Manager {
    fn numbered(&self, number: SpaceNumber) -> BoxFuture<'_, Result<Option<FoundSpace>>> {
        Box::pin(self.located_space(SpaceSelector::Number(number)))
    }

    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<FoundSpace>>> {
        Box::pin(self.located_space(SpaceSelector::id(id)))
    }
}

impl Reach for Manager {
    fn reads<'a>(&'a self, caller: &'a Caller, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.coordination.reaches(self, caller, id, Question::Read))
    }
}

impl Machines for Manager {
    fn numbered(&self, number: MemberNumber) -> BoxFuture<'_, Result<Option<FoundMachine>>> {
        Box::pin(async move {
            let named = self
                .hub
                .named_machine(self, &number.get().to_string())
                .await;
            Ok(unless_absent(named)?.map(|named| FoundMachine {
                id: named.machine.id,
                name: named.machine.name,
            }))
        })
    }
}

impl Repositories for Manager {
    fn numbered(&self, number: RepositoryNumber) -> BoxFuture<'_, Result<Option<FoundRepository>>> {
        let selector = shoal_protocol::repository::Selector::from(number.get().to_string());
        Box::pin(self.found_repository(selector))
    }

    fn repository<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<FoundRepository>>> {
        let selector = shoal_protocol::repository::Selector::Id(id.clone());
        Box::pin(self.found_repository(selector))
    }

    fn item<'a>(
        &'a self,
        id: &'a RepositoryId,
        kind: LinkKind,
        number: u64,
    ) -> BoxFuture<'a, Result<ItemRef>> {
        Box::pin(async move {
            let repository = self.repositories.repository(id.clone()).await?;
            let forge = (self.links)
                .guarded_forge(
                    &repository.path,
                    "a selector of an item needs an origin remote",
                )
                .await?;
            ItemRef::numbered(&forge, kind, number)
        })
    }
}

impl NumberedItems for Manager {
    fn readable_kind<'a>(
        &'a self,
        caller: &'a Caller,
        number: ItemNumber,
    ) -> BoxFuture<'a, Result<Option<ItemKind>>> {
        Box::pin(self.coordination.readable_item_kind(self, caller, number))
    }
}

impl Alerts for Manager {
    fn holds<'a>(&'a self, caller: &'a Caller, number: u64) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let every = shoal_protocol::protocol::AlertsFor::Every;
            let alerts = (self.coordination)
                .alerts_for(self, caller, every, false, u32::MAX)
                .await?;
            Ok(alerts.iter().any(|alert| alert.id.unsigned_abs() == number))
        })
    }
}
