use std::collections::HashMap;

use futures_util::future::{BoxFuture, FutureExt as _};
use shoal_daemon_base::Absent;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::repository_ids::{RepositoryId, RepositoryNumber};
use shoal_ids::space_ids::SpaceNumber;

use super::*;
use crate::daemon::{
    Alerts, FoundRepository, Machines, NumberedItems, Reach, Repositories, Spaces,
};

/// Spaces 3 and 4 of repository 12, of which the caller reads only 3, with
/// thread s3/t2 and approval request s3/ap5.
#[derive(Default)]
struct StandIn {
    spaces: Vec<FoundSpace>,
    unread: Vec<SpaceId>,
    repositories: Vec<FoundRepository>,
    numbered: HashMap<ItemNumber, ItemKind>,
}

fn stand_in() -> StandIn {
    let space = |id: &str, number: u32| FoundSpace {
        id: SpaceId::from(id.to_owned()),
        number: SpaceNumber::new(number),
        name: "work".into(),
        repository: Some(RepositoryId::from("repo".to_owned())),
    };
    let number = |space, item| ItemNumber {
        space: SpaceNumber::new(space),
        item,
    };
    StandIn {
        spaces: vec![space("three", 3), space("four", 4)],
        unread: vec![SpaceId::from("four".to_owned())],
        repositories: vec![FoundRepository {
            id: RepositoryId::from("repo".to_owned()),
            number: RepositoryNumber::new(12),
            name: "shoal".into(),
        }],
        numbered: HashMap::from([
            (number(3, 2), ItemKind::Thread),
            (number(3, 5), ItemKind::Approval),
        ]),
    }
}

impl Daemon for StandIn {
    fn spaces(&self) -> &dyn Spaces {
        self
    }
    fn reach(&self) -> &dyn Reach {
        self
    }
    fn machines(&self) -> &dyn Machines {
        &Absent
    }
    fn repositories(&self) -> &dyn Repositories {
        self
    }
    fn numbered_items(&self) -> &dyn NumberedItems {
        self
    }
    fn alerts(&self) -> &dyn Alerts {
        &Absent
    }
}

impl Spaces for StandIn {
    fn numbered(&self, number: SpaceNumber) -> BoxFuture<'_, Result<Option<FoundSpace>>> {
        let found = self.spaces.iter().find(|space| space.number == number);
        std::future::ready(Ok(found.cloned())).boxed()
    }

    fn space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<FoundSpace>>> {
        let found = self.spaces.iter().find(|space| &space.id == id);
        std::future::ready(Ok(found.cloned())).boxed()
    }
}

impl Reach for StandIn {
    fn reads<'a>(&'a self, _: &'a Caller, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        std::future::ready(Ok(!self.unread.contains(id))).boxed()
    }
}

impl Repositories for StandIn {
    fn numbered(&self, number: RepositoryNumber) -> BoxFuture<'_, Result<Option<FoundRepository>>> {
        let found = self.repositories.iter().find(|repo| repo.number == number);
        std::future::ready(Ok(found.cloned())).boxed()
    }

    fn repository<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Option<FoundRepository>>> {
        let found = self.repositories.iter().find(|repo| &repo.id == id);
        std::future::ready(Ok(found.cloned())).boxed()
    }

    fn item<'a>(
        &'a self,
        _: &'a RepositoryId,
        kind: LinkKind,
        number: u64,
    ) -> BoxFuture<'a, Result<ItemRef>> {
        let route = match kind {
            LinkKind::Issue => "issues",
            LinkKind::Pr => "pulls",
            LinkKind::Ci => "actions/runs",
        };
        let url = format!("https://forge.example/team/shoal/{route}/{number}");
        std::future::ready(ItemRef::parse_kind(kind, &url)).boxed()
    }
}

impl NumberedItems for StandIn {
    fn readable_kind<'a>(
        &'a self,
        _: &'a Caller,
        number: ItemNumber,
    ) -> BoxFuture<'a, Result<Option<ItemKind>>> {
        std::future::ready(Ok(self.numbered.get(&number).copied())).boxed()
    }
}

async fn resolve_in(context: Option<&str>, text: &str) -> Result<Resolved> {
    let context = context.map(|id| SpaceId::from(id.to_owned()));
    let selector = text.parse().unwrap();
    resolve(&stand_in(), Caller::root(), context.as_ref(), selector).await
}

fn refusal(result: Result<Resolved>) -> String {
    format!("{:#}", result.unwrap_err())
}

#[tokio::test]
async fn a_space_resolves_to_its_id_where_the_caller_reads_it() {
    let resolved = resolve_in(None, "s3").await.unwrap();
    assert_eq!(resolved.selector.to_string(), "s3");
    assert!(
        matches!(&resolved.entity, Entity::Space { id, .. } if id.as_str() == "three"),
        "{resolved:?}"
    );
    let refused = refusal(resolve_in(None, "s4").await);
    assert!(refused.contains("s4 is not a space you read"), "{refused}");
    let refused = refusal(resolve_in(None, "s9").await);
    assert!(refused.contains("no space s9"), "{refused}");
}

#[tokio::test]
async fn an_item_without_its_repository_takes_the_context_s_and_reads_without_it() {
    let resolved = resolve_in(Some("three"), "pr42").await.unwrap();
    assert_eq!(resolved.selector.to_string(), "pr42");
    let Entity::Item { url } = &resolved.entity else {
        panic!("{resolved:?}");
    };
    assert_eq!(url.to_string(), "https://forge.example/team/shoal/pulls/42");
}

#[tokio::test]
async fn an_item_outside_the_context_keeps_its_repository() {
    let resolved = resolve_in(None, "r12/ci2765").await.unwrap();
    assert_eq!(resolved.selector.to_string(), "r12/ci2765");
    let refused = refusal(resolve_in(None, "i42").await);
    assert!(refused.contains("r1/i42"), "{refused}");
    let refused = refusal(resolve_in(None, "r13/i42").await);
    assert!(refused.contains("no repository r13"), "{refused}");
}

#[tokio::test]
async fn a_thread_resolves_in_the_context_s_space_and_refuses_the_other_kind() {
    let resolved = resolve_in(Some("three"), "t2").await.unwrap();
    assert_eq!(resolved.selector.to_string(), "t2");
    assert!(
        matches!(resolved.entity, Entity::Thread { number } if number.thread().to_string() == "s3/t2"),
        "{resolved:?}"
    );
    let refused = refusal(resolve_in(None, "s3/ap2").await);
    assert!(refused.contains("s3/t2 is a thread"), "{refused}");
    let refused = refusal(resolve_in(None, "s3/t7").await);
    assert!(refused.contains("no thread s3/t7"), "{refused}");
}
