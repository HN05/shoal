use shoal_daemon_base::callers::Caller;
use shoal_forge::test_support::Server;
use shoal_forge_types::items::{
    link::{ItemKind, LinkKind, Selection},
    list::{Matching, Search, StateFilter},
};
use shoal_protocol::{protocol::ItemContext, space_names::SpaceSelector};

use crate::stand_in::fixture::Fixture;

#[tokio::test]
async fn a_scoped_chat_lists_items_as_the_agent_account() {
    let server = Server::start(|_| (200, Vec::new(), r#"{"total_count":0,"items":[]}"#.into()));
    let host = &server.host;
    let config = format!(
        "[machine.forges.\"{host}\"]\ntype = \"github\"\nuser_token = \"user\"\nagent_token = \"agent\"\n"
    );
    let mut fixture = Fixture::new(&config).await;
    fixture.origin(&format!("http://{host}/team/repo"));
    let chat = fixture.chat("chat", Some("repo"), "chat").await;
    let context = ItemContext::space(SpaceSelector::id(&chat.id)).into();
    let search = Search {
        state: StateFilter::Open,
        labels: Vec::new(),
        author: None,
        text: None,
        matching: Matching::Keyword,
        limit: 1,
    };
    let agent = Caller::of_space(chat.id.clone());
    for caller in [&agent, Caller::root()] {
        let listed =
            (fixture.links).list_items(&fixture.daemon, &context, ItemKind::Issue, &search, caller);
        listed.await.unwrap();
    }
    // The chat's agent reads as its account; the user's own command in the
    // chat with the user's login.
    let accounts: Vec<_> = (server.received().into_iter())
        .map(|request| request.header("Authorization").map(str::to_owned))
        .collect();
    let expected = [
        Some("Bearer agent".to_owned()),
        Some("Bearer user".to_owned()),
    ];
    assert_eq!(accounts, expected);
}

#[tokio::test]
async fn a_chat_reads_in_its_repositorys_checkout() {
    let mut fixture = Fixture::new("").await;
    let origin = "https://github.com/team/repo";
    fixture.origin(origin);
    let chat = fixture.chat("chat", Some("repo"), "chat").await;
    let context = ItemContext::space(SpaceSelector::id(&chat.id));
    let forge = fixture.links.context_forge(&fixture.daemon, &context);
    assert!(forge.await.unwrap() == fixture.links.forges.forge(origin).await.unwrap());
}

#[tokio::test]
async fn a_checkout_without_an_origin_selects_an_item_by_its_url() {
    let fixture = Fixture::new("").await;
    let url = "https://github.com/team/other/issues/7";
    let selection = Selection {
        kind: Some(LinkKind::Issue),
        input: Some(url.parse().unwrap()),
    };
    let checkout = ItemContext::Checkout("repo".into()).into();
    let selected = (fixture.links).select_context_items(
        &fixture.daemon,
        &checkout,
        &selection,
        true,
        Caller::root(),
    );
    let selected = selected.await.unwrap();
    assert_eq!(selected.items.len(), 1);
    assert_eq!(selected.items[0].url, url.parse().unwrap());
}
