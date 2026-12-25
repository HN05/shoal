use std::{collections::BTreeMap, path::Path};

use shoal_core::{config::repo::ConfigLayers, test_support::global_config};
use shoal_protocol::{agent::Agent, model::LinkedItem, test_support};

use super::*;
use crate::stand_in::{Fixture, herdr::HerdrTab};

fn place(host: HostName, id: &str) -> Origin {
    Origin {
        host,
        group: None,
        place: Some(id.into()),
        data: BTreeMap::new(),
        owned: true,
        instance: None,
        nested: None,
    }
}

fn execution(id: &str, agent: Option<&str>, origin: Origin) -> Execution {
    let mut execution = test_support::execution(id, "space");
    execution.agent = agent.map(Agent::from);
    execution.origin = Some(origin);
    execution
}

#[test]
fn a_space_shows_in_its_agents_places_and_its_own_but_not_in_a_commands() {
    let (agents, own) = (place(HostName::Rex, "agent"), place(HostName::Rex, "own"));
    let executions = vec![
        execution("agent", Some("claude"), agents.clone()),
        execution("command", None, place(HostName::Rex, "users")),
    ];
    let shown = shown_places(executions, [agents.clone(), own.clone()]);
    assert_eq!(shown, [agents, own]);
}

#[test]
fn only_enabled_hosts_that_name_their_places_relabel_them() {
    let shown = || {
        vec![
            place(HostName::Tmux, "%1"),
            place(HostName::Zmx, "session"),
            place(HostName::Tmux, "%2"),
        ]
    };
    let relabelled = |config: &str| -> Vec<_> {
        let settings = global_config(config)
            .resolve(&ConfigLayers::default())
            .unwrap();
        (shown_by_host(&settings, shown()).into_iter())
            .map(|shown| (shown.host, shown.places.len(), shown.template))
            .collect()
    };
    assert_eq!(relabelled(""), []);
    assert_eq!(
        relabelled("[terminal.tmux]\nenabled = true\nwindow_name = '{repo}: {name}'"),
        [(HostName::Tmux, 2, Some("{repo}: {name}".into()))]
    );
}

#[test]
fn a_template_labels_a_place_with_the_earlier_and_the_new_name() {
    let repository = test_support::repository("repo", Path::new("/work/repo"));
    let mut workspace = test_support::workspace("w", "repo", "topic", Path::new("/work/topic"));
    workspace.name = "Login retries".into();
    let labels = |template: &str| {
        let name = PlaceName::new(
            Some(template.into()),
            &repository,
            Some((42, "Login fails")),
        );
        Labels::templated(&name, &workspace, &"Login".into())
    };
    assert_eq!(
        labels("{branch} #{issue_number} {name}"),
        Labels {
            expected: "topic #42 Login".into(),
            new: "topic #42 Login retries".into(),
        }
    );
    let unnamed = labels("{issue_title}");
    assert_eq!(unnamed.expected, unnamed.new);
}

/// The fixture's daemon fails the test when it looks up an issue.
#[tokio::test]
async fn a_template_without_issue_fields_needs_no_issue_lookup() {
    let config = "[terminal.herdr]\nenabled = true\ntab_name = '{repo}: {name}'";
    let fixture = Fixture::with_config(config).await;
    let id = fixture.workspace("login").await.id;
    fixture.update_space(&id, |space| {
        space.links.issues = vec![LinkedItem {
            url: "https://forge.example/owner/repo/issues/42"
                .parse()
                .unwrap(),
            title: None,
        }];
    });
    let tab = HerdrTab::opened_for(&fixture, &id, "repo: login").await;
    fixture.update_space(&id, |space| space.name = "retries".into());

    (fixture.agents)
        .relabel_space_places(&*fixture.daemon, &id, &"login".into(), Caller::root())
        .await;

    assert_eq!(tab.label(), "repo: retries");
}

#[tokio::test]
async fn relabels_that_arrive_out_of_order_leave_the_latest_name() {
    let fixture = Fixture::with_config("[terminal.herdr]\nenabled = true").await;
    let id = fixture.workspace("first").await.id;
    let tab = HerdrTab::opened_for(&fixture, &id, "first").await;
    // Both renames committed before either relabeled the tab.
    fixture.update_space(&id, |space| space.name = "third".into());
    let relabel = async |previous: &str| {
        (fixture.agents)
            .relabel_space_places(&*fixture.daemon, &id, &previous.into(), Caller::root())
            .await;
    };

    relabel("second").await;
    assert_eq!(tab.label(), "first");
    relabel("first").await;
    assert_eq!(tab.label(), "third");
}
