use super::*;

#[tokio::test]
async fn a_space_reads_as_its_row_overview_section_and_labels() {
    let fixture = Fixture::start().await;
    let forge = Server::start(|_| (404, Vec::new(), Vec::new()));
    let _forge = serve_forge(&fixture, forge, "").await;
    let mut user = fixture.client(fixture.user()).await;
    let space = fixture.space();

    let rows = json!({"paths": [space], "layout": "full"});
    let rows = user.result("shoal/views/rows", rows).await;
    let overview = json!({"selector": space});
    let overview = user.result("shoal/views/overview", overview).await;
    let section = json!({"selector": space, "section": "progress"});
    let section = user.result("shoal/views/read_section", section).await;
    let labels = user
        .result("shoal/views/labels", json!({"target": space}))
        .await;
    let counts = user.result("shoal/views/labels", json!({})).await;

    conforms(&rows, "shoal/views/rows");
    assert_eq!(rows["total"], 1, "{rows}");
    assert_eq!(rows["rows"][0]["selector"], space, "{rows}");
    assert_eq!(rows["rows"][0]["detailed"], true, "{rows}");
    conforms(&overview, "shoal/views/overview");
    conforms(&section, "shoal/views/read_section");
    conforms(&labels, "shoal/views/labels");
    conforms(&counts, "shoal/views/labels");
}

#[tokio::test]
async fn a_current_path_names_the_space_of_the_agent_whose_row_names_it() {
    let fixture = Fixture::start().await;
    let other = fixture.daemon.workspace("second").await;
    let mut agent = fixture.client(fixture.agent(&other).await).await;

    let rows = agent
        .result("shoal/views/rows", json!({"paths": ["s."]}))
        .await;
    let named = json!({"selector": rows["rows"][0]["selector"]});
    let overview = agent.result("shoal/views/overview", named).await;

    conforms(&rows, "shoal/views/rows");
    let own = SpaceSelector::Number(other.number).to_string();
    assert_eq!(rows["rows"][0]["selector"], own, "{rows}");
    conforms(&overview, "shoal/views/overview");
}

#[tokio::test]
async fn a_bare_item_from_a_checkout_outside_any_space_is_of_its_repository() {
    let fixture = Fixture::start().await;
    let _forge = serve_forge(&fixture, open_issue_seven(), "").await;
    let mut in_checkout = client_in_checkout(&fixture).await;
    let mut user = fixture.client(fixture.user()).await;

    let bare = json!({"paths": ["i7"], "layout": "summary"});
    let rows = in_checkout.result("shoal/views/rows", bare.clone()).await;
    let here = in_checkout
        .result("shoal/views/labels", json!({"target": "r."}))
        .await;
    let refused = user.call("shoal/views/rows", bare).await;
    let missing = user
        .call("shoal/views/rows", json!({"paths": ["r."]}))
        .await;

    conforms(&rows, "shoal/views/rows");
    let repository = here["entities"][0]["selector"].as_str().unwrap();
    assert!(repository.starts_with('r'), "{here}");
    assert_eq!(
        rows["rows"][0]["selector"],
        format!("{repository}/i7"),
        "{rows}"
    );
    assert_eq!(error_code(&refused).1, Some("not_found"), "{refused}");
    assert_eq!(refused["error"], missing["error"], "{refused}");
}

#[tokio::test]
async fn an_item_in_a_state_from_a_checkout_outside_any_space_is_of_its_repository() {
    let fixture = Fixture::start().await;
    let _forge = serve_forge(&fixture, open_issue_seven(), "").await;
    let mut in_checkout = client_in_checkout(&fixture).await;

    let open = json!({"paths": ["i7:open"], "layout": "summary"});
    let rows = in_checkout.result("shoal/views/rows", open).await;

    conforms(&rows, "shoal/views/rows");
    let repository = format!("r{}", fixture.daemon.repository.number.get());
    assert_eq!(rows["total"], 1, "{rows}");
    assert_eq!(
        rows["rows"][0]["selector"],
        format!("{repository}/i7"),
        "{rows}"
    );
}

#[tokio::test]
async fn a_named_space_or_repository_decides_a_bare_item_over_the_checkout() {
    let fixture = Fixture::start().await;
    let _forge = serve_forge(&fixture, open_issue_seven(), "").await;
    let mut in_checkout = client_in_checkout(&fixture).await;
    let mut elsewhere = fixture.client(fixture.user()).await;
    let repository = format!("r{}", fixture.daemon.repository.number.get());

    for path in ["i7", "i7:open"] {
        for place in [
            json!({"space": fixture.space()}),
            json!({"repository": repository}),
        ] {
            let mut request = json!({"paths": [path], "layout": "summary"});
            request
                .as_object_mut()
                .unwrap()
                .extend(place.as_object().unwrap().clone());
            let here = in_checkout.call("shoal/views/rows", request.clone()).await;
            let there = elsewhere.call("shoal/views/rows", request).await;

            assert_eq!(here["result"], there["result"], "{path} {place}: {here}");
            assert_eq!(here["error"], there["error"], "{path} {place}: {here}");
        }
    }
}

fn open_issue_seven() -> Server {
    Server::start(|request| {
        let (_, path) = request.line.split_once(' ').unwrap();
        let body = match path.split('?').next().unwrap_or_default() {
            "/api/v1/user" => json!({"login": "shoal-user"}),
            "/api/v1/repos/team/repo/issues/7" => {
                json!({"number": 7, "title": "Bug", "state": "open", "assignees": []})
            }
            _ => return (404, Vec::new(), Vec::new()),
        };
        (200, Vec::new(), body.to_string().into())
    })
}

async fn client_in_checkout(fixture: &Fixture) -> Client {
    let checkout = fixture.daemon.repository.path.clone();
    let mut client = Client::connect_in(fixture.user(), Some(checkout));
    client.initialize().await;
    client
}

#[tokio::test]
async fn a_labels_target_resolves_its_current_step_where_the_client_runs() {
    let fixture = Fixture::start().await;
    let other = fixture.daemon.workspace("second").await;
    let mut agent = fixture.client(fixture.agent(&other).await).await;
    let mut user = fixture.client(fixture.user()).await;

    let own = agent
        .result("shoal/views/labels", json!({"target": "s."}))
        .await;
    let machine = user
        .result("shoal/views/labels", json!({"target": "m."}))
        .await;
    let innermost = user
        .result("shoal/views/labels", json!({"target": "."}))
        .await;

    conforms(&own, "shoal/views/labels");
    let space = SpaceSelector::Number(other.number).to_string();
    assert_eq!(own["entities"][0]["selector"], space, "{own}");
    conforms(&machine, "shoal/views/labels");
    assert_eq!(machine["entities"][0]["kind"], "machine", "{machine}");
    assert_eq!(innermost, machine);
}

#[tokio::test]
async fn invalid_current_members_and_label_steps_are_invalid_targets() {
    let fixture = Fixture::start().await;
    let mut agent = fixture
        .client(fixture.agent(&fixture.workspace).await)
        .await;

    let member = agent
        .call("shoal/views/rows", json!({"paths": ["./memory/free"]}))
        .await;
    let label = agent
        .call("shoal/views/labels", json!({"target": "i."}))
        .await;

    for refused in [member, label] {
        assert_eq!(error_code(&refused).1, Some("invalid_target"), "{refused}");
    }
}

#[tokio::test]
async fn a_lease_path_without_a_space_is_of_the_one_named_or_run_in() {
    let fixture = Fixture::start().await;
    let other = fixture.daemon.workspace("second").await;
    let mut agent = fixture.client(fixture.agent(&other).await).await;
    let mut user = fixture.client(fixture.user()).await;
    let own = SpaceSelector::Number(other.number).to_string();

    let bare = json!({"paths": ["ports"]});
    let run_in = agent.result("shoal/views/rows", bare.clone()).await;
    let named = json!({"paths": ["ports"], "space": own});
    let named = user.result("shoal/views/rows", named).await;
    let refused = user.call("shoal/views/rows", bare).await;
    let section = json!({"selector": own, "section": "ports"});
    let section = user.result("shoal/views/read_section", section).await;

    for rows in [run_in, named] {
        conforms(&rows, "shoal/views/rows");
        assert_eq!(rows["rows"][0]["selector"], own, "{rows}");
        assert_eq!(rows["rows"][0]["sections"][0]["section"], "ports", "{rows}");
    }
    assert_eq!(error_code(&refused).1, Some("invalid_target"), "{refused}");
    conforms(&section, "shoal/views/read_section");
}
