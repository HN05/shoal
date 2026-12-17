use super::*;

fn continuing(origin: Origin) -> Setup {
    Setup { origin, ..setup() }
}

/// What a start began, with the ID of its session and its options.
type Begun = (Began, String, Vec<ConfigOption>);

async fn start(agent: Agent, setup: Setup) -> anyhow::Result<Begun> {
    let started = agent.start(setup).await?;
    Ok((
        started.began,
        started.session.id().to_owned(),
        started.options,
    ))
}

#[tokio::test]
async fn resume_continues_the_session_where_the_agent_resumes_sessions() {
    let handler = Arc::new(Handed::default());
    let begun = run(
        handler.clone(),
        async |agent| start(agent, continuing(Origin::Resume("old".into()))).await,
        async |mut agent| {
            agent
                .advertise(json!({"sessionCapabilities": {"resume": {}}, "loadSession": true}))
                .await;
            let resumed = agent.answer("session/resume", json!({})).await;
            assert_eq!(resumed["sessionId"], "old");
            assert_eq!(resumed["cwd"], "/work");
        },
    )
    .await;
    let (began, id, _) = begun.unwrap_or_else(|error| panic!("{error:#}"));
    assert_eq!((began, id.as_str()), (Began::Resumed, "old"));
    let records = handler
        .records
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    assert!(
        matches!(&records[..], [(method, Message::Result(_))] if method == "initialize"),
        "{records:?}"
    );
}

#[tokio::test]
async fn load_continues_the_session_without_hearing_its_replayed_history() {
    let handler = Arc::new(Handed::default());
    let begun = run(
        handler.clone(),
        async |agent| start(agent, continuing(Origin::Resume("old".into()))).await,
        async |mut agent| {
            agent.advertise(json!({"loadSession": true})).await;
            let load = agent.read().await;
            assert_eq!(load["method"], "session/load", "{load}");
            let replayed = json!({"sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "Earlier."}});
            agent
                .write(json!({"jsonrpc": "2.0", "method": "session/update",
                    "params": {"sessionId": "old", "update": replayed}}))
                .await;
            agent
                .write(json!({"jsonrpc": "2.0", "id": load["id"], "result": {}}))
                .await;
        },
    )
    .await;
    let (began, id, _) = begun.unwrap_or_else(|error| panic!("{error:#}"));
    assert_eq!((began, id.as_str()), (Began::Resumed, "old"));
    let updates = handler
        .updates
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    assert!(updates.is_empty(), "{updates:?}");
}

#[tokio::test]
async fn resume_starts_a_new_session_where_the_agent_neither_resumes_nor_loads() {
    let begun = run(
        Arc::new(Handed::default()),
        async |agent| start(agent, continuing(Origin::Resume("old".into()))).await,
        async |mut agent| {
            agent.initialize(json!({})).await;
        },
    )
    .await;
    let (began, id, _) = begun.unwrap_or_else(|error| panic!("{error:#}"));
    assert_eq!((began, id.as_str()), (Began::New, "s1"));
}

#[tokio::test]
async fn resume_starts_a_new_session_where_the_agent_does_not_have_the_session() {
    let begun = run(
        Arc::new(Handed::default()),
        async |agent| start(agent, continuing(Origin::Resume("old".into()))).await,
        async |mut agent| {
            agent
                .advertise(json!({"sessionCapabilities": {"resume": {}}}))
                .await;
            let resume = agent.read().await;
            assert_eq!(resume["method"], "session/resume", "{resume}");
            agent
                .write(json!({"jsonrpc": "2.0", "id": resume["id"],
                    "error": {"code": -32002, "message": "session not found"}}))
                .await;
            agent
                .answer("session/new", json!({"sessionId": "s1"}))
                .await;
        },
    )
    .await;
    let (began, id, _) = begun.unwrap_or_else(|error| panic!("{error:#}"));
    assert_eq!((began, id.as_str()), (Began::New, "s1"));
}

#[tokio::test]
async fn fork_starts_a_new_session_from_the_forked_one_with_its_options() {
    let begun = run(
        Arc::new(Handed::default()),
        async |agent| start(agent, continuing(Origin::Fork("old".into()))).await,
        async |mut agent| {
            agent
                .advertise(json!({"sessionCapabilities": {"fork": {}}}))
                .await;
            let model = json!({"id": "model", "name": "Model", "category": "model",
                "type": "select", "currentValue": "small", "options": [
                    {"value": "small", "name": "Small"}, {"value": "big", "name": "Big"}]});
            let switch = json!({"id": "fast", "name": "Fast", "type": "boolean",
                "currentValue": false});
            let answer = json!({"sessionId": "s2", "configOptions": [model, switch]});
            let forked = agent.answer("session/fork", answer).await;
            assert_eq!(forked["sessionId"], "old");
        },
    )
    .await;
    let (began, id, options) = begun.unwrap_or_else(|error| panic!("{error:#}"));
    assert_eq!((began, id.as_str()), (Began::Forked, "s2"));
    let value = |id: &str, name: &str| OptionValue {
        id: id.into(),
        name: name.into(),
    };
    assert_eq!(
        options,
        [ConfigOption {
            id: "model".into(),
            category: Some(OptionCategory::Model),
            values: vec![value("small", "Small"), value("big", "Big")],
        }]
    );
}

#[tokio::test]
async fn fork_fails_where_the_agent_does_not_advertise_forking() {
    let begun = run(
        Arc::new(Handed::default()),
        async |agent| start(agent, continuing(Origin::Fork("old".into()))).await,
        async |mut agent| {
            agent.advertise(json!({})).await;
        },
    )
    .await;
    let error = begun.map(drop).unwrap_err().to_string();
    assert!(error.contains("does not fork"), "{error}");
}

#[tokio::test]
async fn set_option_asks_for_the_value_and_returns_the_options_after_it() {
    let set = run(
        Arc::new(Handed::default()),
        async |agent| {
            let started = agent.start(setup()).await?;
            started.session.set_option("model", "big").await
        },
        async |mut agent| {
            agent.initialize(json!({})).await;
            let effort = json!({"id": "effort", "name": "Effort", "type": "select",
                "category": "thought_level", "currentValue": "low",
                "options": [{"value": "low", "name": "Low"}]});
            let answer = json!({"configOptions": [effort]});
            let request = agent.answer("session/set_config_option", answer).await;
            assert_eq!(
                request,
                json!({"sessionId": "s1", "configId": "model", "value": "big"})
            );
        },
    )
    .await;
    let options = set.unwrap_or_else(|error| panic!("{error:#}"));
    let ids: Vec<_> = (options.iter())
        .map(|option| (option.id.as_str(), option.category))
        .collect();
    assert_eq!(ids, [("effort", Some(OptionCategory::ThoughtLevel))]);
}

#[test]
fn recorded_initialize_answer_tells_what_the_agent_advertised() {
    let answer = json!({"protocolVersion": 1, "agentCapabilities": {
        "loadSession": true, "sessionCapabilities": {"fork": {}}}});
    let advertised = Advertised::recorded(&answer);
    assert!(
        advertised
            .is_some_and(|advertised| advertised.load && advertised.fork && !advertised.resume),
        "{advertised:?}"
    );
    assert_eq!(Advertised::recorded(&json!({"sessionId": "s1"})), None);
}
