use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;

use super::item_selectors;
use crate::stand_in::stand_in;

async fn selectors(context: Option<&str>) -> Vec<String> {
    let urls: Vec<ItemRef> = [
        "https://forge.example/team/shoal/pulls/7",
        "https://forge.example/team/site/issues/3",
        "https://forge.example/team/unregistered/pulls/7",
    ]
    .map(|url| url.parse().unwrap())
    .into();
    let context = context.map(|id| SpaceId::from(id.to_owned()));
    let named = item_selectors(&stand_in(), context.as_ref(), urls).await;
    (named.unwrap().iter())
        .map(|item| item.selector.to_string())
        .collect()
}

#[tokio::test]
async fn an_item_is_named_as_its_reader_names_it() {
    assert_eq!(selectors(None).await, ["r12/pr7", "r9/i3"]);
    assert_eq!(selectors(Some("three")).await, ["pr7", "r9/i3"]);
}
