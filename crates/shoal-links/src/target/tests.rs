use std::{collections::HashSet, sync::Arc};

use shoal_protocol::model::Actor;

use crate::issue::Assignment;

use shoal_forge_types::items::link::LinkKind;

use super::*;
use crate::stand_in::{record, service};

/// The links' service over a workspace whose assigned issues are `urls`,
/// and the workspace's ID.
async fn assigned(root: &tempfile::TempDir, urls: &[&str]) -> (Arc<Links>, SpaceId) {
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let workspace =
        shoal_protocol::test_support::workspace("workspace", "repo", "fix", root.path());
    record(&store, &workspace).await;
    let links = service(root.path(), store.clone(), "");
    let (assigning, id) = (links.clone(), workspace.id.clone());
    let urls: Vec<String> = urls.iter().map(|url| (*url).to_owned()).collect();
    store
        .write(move |tx| {
            for url in &urls {
                let issue = ItemRef::parse_kind(LinkKind::Issue, url)?;
                let assignment = Assignment::sole(Actor::User);
                drop(assigning.assign(
                    tx,
                    &id,
                    &issue,
                    (&assignment, &HashSet::new()),
                    &shoal_store::tree::OwnAgents::default(),
                )?);
            }
            Ok(())
        })
        .await
        .unwrap();
    (links, workspace.id)
}

/// The number of the issue `named` names on `forge`, else of the one
/// assigned to `id`.
async fn linked(links: &Links, id: &SpaceId, forge: &str, named: Option<&str>) -> Result<u64> {
    let forge = ForgeRepo::parse(forge).unwrap();
    let named = named.map(|named| named.parse().unwrap());
    let issue = links.named_or_linked(named, Some(id), &forge, ItemKind::Issue);
    Ok(issue.await?.number().get())
}

#[tokio::test]
async fn a_linked_item_of_an_earlier_origin_is_not_taken_for_the_current_ones() {
    let root = tempfile::tempdir().unwrap();
    let (links, id) = assigned(&root, &["https://forge.example/team/old/issues/7"]).await;
    let old = linked(&links, &id, "https://forge.example/team/old", None);
    assert_eq!(old.await.unwrap(), 7);
    // After its origin moved to another repository, issue 7 there is another issue.
    let new = linked(&links, &id, "https://forge.example/team/new", None);
    assert!(new.await.is_err());
}

#[tokio::test]
async fn several_assigned_issues_need_the_number_of_the_one_acted_on() {
    let root = tempfile::tempdir().unwrap();
    let (links, id) = assigned(
        &root,
        &[
            "https://forge.example/team/repo/issues/7",
            "https://forge.example/team/repo/issues/8",
        ],
    )
    .await;
    let forge = "https://forge.example/team/repo";
    let error = linked(&links, &id, forge, None).await.unwrap_err();
    assert!(format!("{error:#}").contains("several"), "{error:#}");
    assert_eq!(linked(&links, &id, forge, Some("8")).await.unwrap(), 8);
}
