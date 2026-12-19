use shoal_protocol::agent_ends::EndCause;
use std::collections::BTreeMap;

use shoal_protocol::demos::{Launch, PORT, Preset, Scheme};
use shoal_protocol::space_names::SpaceSelector;

use crate::stand_in::Fixture;

fn launch(id: &str, name: &str) -> Launch {
    Launch {
        id: id.into(),
        name: name.into(),
        preset: None,
        open: None,
        scheme: None,
        viewer_command: None,
        environment: BTreeMap::new(),
        origin: shoal_terminal::sessions::Origin::created(
            shoal_terminal::sessions::HostName::Zmx,
            format!("session-{name}"),
        ),
    }
}

#[tokio::test]
async fn running_web_demos_list_their_url() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("first").await;
    let mut site = launch("launch", "site");
    site.preset = Some(Preset::Web);
    site.scheme = Some(Scheme::Https);
    site.environment = BTreeMap::from([(PORT.into(), "49200".into())]);
    let mut dns = launch("dns", "dns");
    dns.preset = Some(Preset::Server);
    dns.environment = site.environment.clone();
    for demo in [site, dns] {
        fixture.demo(&workspace.id, demo).await;
    }
    let selector = SpaceSelector::id(&workspace.id);
    let listed = fixture.demos.list(&*fixture.daemon, Some(&selector)).await;
    let urls: Vec<_> = (listed.unwrap().into_iter())
        .map(|demo| (demo.launch.name, demo.url))
        .collect();
    assert_eq!(
        urls,
        [
            ("dns".to_owned(), None),
            (
                "site".to_owned(),
                Some("https://localhost:49200".to_owned())
            )
        ]
    );
}

#[tokio::test]
async fn stopping_every_demo_stops_those_of_every_workspace() {
    let fixture = Fixture::new().await;
    let (first, second) = (
        fixture.workspace("first").await,
        fixture.workspace("second").await,
    );
    let site = fixture.demo(&first.id, launch("site", "site")).await;
    let tui = fixture.demo(&second.id, launch("tui", "tui")).await;
    (fixture.demos)
        .stop_all(&*fixture.daemon, EndCause::MachinePause)
        .await
        .unwrap();
    let mut asked = fixture.asked_to_stop();
    asked.sort();
    let mut running = vec![site.execution_id, tui.execution_id];
    running.sort();
    assert_eq!(asked, running);
}

#[tokio::test]
async fn a_screen_read_matches_both_workspace_and_demo_name() {
    let fixture = Fixture::new().await;
    let first = fixture.workspace("first").await;
    let second = fixture.workspace("second").await;
    fixture.demo(&first.id, launch("one", "site")).await;
    fixture.demo(&second.id, launch("two", "tui")).await;
    let selector = SpaceSelector::id(&first.id);
    let read = |name| fixture.demos.screen(&*fixture.daemon, &selector, name, 1);
    let missing = read("tui").await.unwrap_err().to_string();
    assert!(
        missing.contains("first has no running demo tui"),
        "{missing}"
    );

    fixture.show("starting\nready\n");
    let shown = read("site").await.unwrap();
    assert_eq!(shown.name, "site");
    assert_eq!(shown.screen, "ready");
    fixture.show("\n");
    assert_eq!(read("site").await.unwrap().screen, "");
}

#[tokio::test]
async fn keys_reach_only_the_named_demo_of_the_named_workspace() {
    let fixture = Fixture::new().await;
    let first = fixture.workspace("first").await;
    let second = fixture.workspace("second").await;
    let mut target = launch("one", "tui");
    target.origin = shoal_terminal::sessions::Origin::created(
        shoal_terminal::sessions::HostName::Zmx,
        "first-tui".into(),
    );
    fixture.demo(&first.id, target.clone()).await;
    fixture.demo(&second.id, launch("two", "tui")).await;
    let selector = SpaceSelector::id(&first.id);
    let send = |name| {
        fixture
            .demos
            .send_keys(&*fixture.daemon, &selector, name, "q")
    };
    let missing = send("site").await.unwrap_err().to_string();
    assert!(
        missing.contains("first has no running demo site"),
        "{missing}"
    );
    assert!(fixture.typed().is_empty());

    send("tui").await.unwrap();
    assert_eq!(fixture.typed(), [(target.origin, "q".to_owned())]);
}
