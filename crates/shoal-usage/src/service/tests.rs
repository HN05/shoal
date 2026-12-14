use std::{fs::OpenOptions, io::Write as _};

use serde_json::{Value, json};
use shoal_protocol::usage::{Account, Login};
use shoal_store::log::{self, EntryClass, Query, Sequence};

use super::*;
use crate::{
    entries::Made,
    record::{Agent, Usage},
    stand_in::Fixture,
    summaries::{Group, Summary, SummaryKind, counted},
};

fn line(record: &Value) -> String {
    format!("{record}\n")
}

fn prompt() -> String {
    line(&json!({"type": "user", "message": {"role": "user", "content": "go"}}))
}

fn block(id: &str, block: u64) -> String {
    let usage = json!({"input_tokens": 5, "output_tokens": block * 10 + 1});
    let message = json!({
        "id": id,
        "model": "claude-opus-5-5",
        "content": [{"type": "text", "text": "working"}],
        "usage": usage,
    });
    line(&json!({"type": "assistant", "message": message}))
}

fn append(path: &std::path::Path, text: &str) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

async fn recorded(fixture: &Fixture) -> Vec<(SpaceId, Usage)> {
    let query = Query {
        class: Some(EntryClass::Usage),
        ..Query::after(Sequence::START, 1_000)
    };
    let entries = (fixture.store)
        .read_log(move |db| log::entries(db, &query))
        .await
        .unwrap();
    (entries.into_iter())
        .map(|entry| {
            let space = entry.header.space.unwrap();
            (space, entry.body.unwrap().decode().unwrap())
        })
        .collect()
}

async fn told(fixture: &Fixture) -> Vec<(String, String, Option<u32>, u64)> {
    (recorded(fixture).await.into_iter())
        .map(|(space, usage)| {
            let response = usage.response.unwrap_or_default();
            (space.to_string(), response, usage.turn, usage.tokens.output)
        })
        .collect()
}

fn told_as(
    space: &str,
    response: &str,
    turn: u32,
    output: u64,
) -> (String, String, Option<u32>, u64) {
    (space.to_owned(), response.to_owned(), Some(turn), output)
}

#[tokio::test]
async fn a_turn_end_records_each_response_of_the_agents_session() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    let transcript = fixture.transcript("c1");
    append(&transcript, &(prompt() + &block("m1", 1) + &block("m1", 2)));
    let mut readings = Readings::default();
    fixture.meter.turn_ended(
        space.clone(),
        Some(ExecutionId::from("e1")),
        UnixTime::now(),
    );
    fixture
        .meter
        .read_asked(&fixture.daemon, &mut readings)
        .await;
    let records = recorded(&fixture).await;
    let expected = Usage {
        machine: Some("m-desk".into()),
        execution: ExecutionId::from("e1"),
        session: AgentSessionId::from("c1"),
        agent: Agent::Main,
        turn: Some(1),
        response: Some("m1".to_owned()),
        tool: crate::record::Tool {
            name: "claude".to_owned(),
            version: None,
        },
        model: Some("claude-opus-5-5".to_owned()),
        service_tier: None,
        mode: "worker".to_owned(),
        origin: Some(fixture.root.path().join("app").display().to_string()),
        account: None,
        tokens: shoal_protocol::usage::Tokens {
            uncached: 5,
            output: 21,
            ..Default::default()
        },
    };
    assert_eq!(records, [(space, expected)]);
}

#[tokio::test]
async fn a_later_turn_records_only_the_responses_it_added() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    let transcript = fixture.transcript("c1");
    let mut readings = Readings::default();
    append(&transcript, &(prompt() + &block("m1", 1)));
    fixture.meter.turn_ended(
        space.clone(),
        Some(ExecutionId::from("e1")),
        UnixTime::now(),
    );
    fixture
        .meter
        .read_asked(&fixture.daemon, &mut readings)
        .await;
    append(&transcript, &(prompt() + &block("m2", 1)));
    fixture.meter.turn_ended(
        space.clone(),
        Some(ExecutionId::from("e1")),
        UnixTime::now(),
    );
    fixture
        .meter
        .read_asked(&fixture.daemon, &mut readings)
        .await;
    assert_eq!(
        told(&fixture).await,
        [told_as("s1", "m1", 1, 11), told_as("s1", "m2", 2, 11)]
    );
}

#[tokio::test]
async fn a_restarted_daemon_reads_what_was_left_unread_and_counts_nothing_again() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    let transcript = fixture.transcript("c1");
    append(&transcript, &(prompt() + &block("m1", 1)));
    fixture.meter.turn_ended(
        space.clone(),
        Some(ExecutionId::from("e1")),
        UnixTime::now(),
    );
    (fixture.meter)
        .read_asked(&fixture.daemon, &mut Readings::default())
        .await;
    append(&transcript, &(prompt() + &block("m2", 1)));
    let restarted = fixture.restarted();
    let mut readings = Readings::default();
    restarted.ask(space.clone(), Cause::Started);
    restarted.read_asked(&fixture.daemon, &mut readings).await;
    restarted.turn_ended(
        space.clone(),
        Some(ExecutionId::from("e1")),
        UnixTime::now(),
    );
    restarted.read_asked(&fixture.daemon, &mut readings).await;
    assert_eq!(
        told(&fixture).await,
        [told_as("s1", "m1", 1, 11), told_as("s1", "m2", 2, 11)]
    );
}

#[tokio::test]
async fn a_start_leaves_a_session_read_to_its_end() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    append(&fixture.transcript("c1"), &(prompt() + &block("m1", 1)));
    fixture.meter.turn_ended(
        space.clone(),
        Some(ExecutionId::from("e1")),
        UnixTime::now(),
    );
    let mut readings = Readings::default();
    fixture
        .meter
        .read_asked(&fixture.daemon, &mut readings)
        .await;
    let restarted = fixture.restarted();
    restarted.ask(space.clone(), Cause::Started);
    restarted
        .read_asked(&fixture.daemon, &mut Readings::default())
        .await;
    let position = positions::of(&fixture.store.state(), &space, &AgentSessionId::from("c1"));
    assert!(
        position.is_some(),
        "the first reading recorded its position"
    );
    assert_eq!(told(&fixture).await, [told_as("s1", "m1", 1, 11)]);
}

#[tokio::test]
async fn a_forks_copies_of_another_spaces_responses_count_once() {
    let fixture = Fixture::new().await;
    let parent = fixture.space("parent", "worker").await;
    let child = fixture.space("child", "worker").await;
    fixture.runs(&parent, "e1", "c1").await;
    fixture.runs(&child, "e2", "c2").await;
    let copied = prompt() + &block("m1", 1);
    append(&fixture.transcript("c1"), &copied);
    append(
        &fixture.transcript("c2"),
        &(copied + &prompt() + &block("m2", 1)),
    );
    let mut readings = Readings::default();
    fixture.meter.turn_ended(
        parent.clone(),
        Some(ExecutionId::from("e1")),
        UnixTime::now(),
    );
    fixture.meter.turn_ended(
        child.clone(),
        Some(ExecutionId::from("e2")),
        UnixTime::now(),
    );
    fixture
        .meter
        .read_asked(&fixture.daemon, &mut readings)
        .await;
    assert_eq!(
        told(&fixture).await,
        [
            told_as("parent", "m1", 1, 11),
            told_as("child", "m2", 2, 11)
        ]
    );
}

async fn read(fixture: &Fixture, meter: &Meter, readings: &mut Readings) {
    meter.read_asked(&fixture.daemon, readings).await;
}

#[tokio::test]
async fn an_exit_records_the_response_its_turn_left_open() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    append(&fixture.transcript("c1"), &(prompt() + &block("m1", 1)));
    fixture.end(&space, "e1", "c1", false).await;
    fixture.meter.exited(space.clone());
    let mut readings = Readings::default();
    read(&fixture, &fixture.meter, &mut readings).await;
    assert_eq!(told(&fixture).await, [told_as("s1", "m1", 1, 11)]);
    assert!(readings.sessions.is_empty(), "a finished reading is kept");
}

#[tokio::test]
async fn an_exit_records_what_a_session_its_space_forgot_gained() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    let transcript = fixture.transcript("c1");
    append(&transcript, &(prompt() + &block("m1", 1)));
    let mut readings = Readings::default();
    let execution = Some(ExecutionId::from("e1"));
    (fixture.meter).turn_ended(space.clone(), execution, UnixTime::now());
    read(&fixture, &fixture.meter, &mut readings).await;
    append(&transcript, &(prompt() + &block("m2", 1)));
    fixture.end(&space, "e1", "c1", true).await;
    fixture.meter.exited(space.clone());
    read(&fixture, &fixture.meter, &mut readings).await;
    assert_eq!(
        told(&fixture).await,
        [told_as("s1", "m1", 1, 11), told_as("s1", "m2", 2, 11)]
    );
}

#[tokio::test]
async fn an_exit_before_any_reading_records_the_session_its_space_forgot() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    append(&fixture.transcript("c1"), &(prompt() + &block("m1", 1)));
    fixture.end(&space, "e1", "c1", true).await;
    fixture.meter.exited(space.clone());
    read(&fixture, &fixture.meter, &mut Readings::default()).await;
    assert_eq!(told(&fixture).await, [told_as("s1", "m1", 1, 11)]);
}

#[tokio::test]
async fn a_start_finishes_the_session_of_an_end_no_reading_took() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    append(&fixture.transcript("c1"), &(prompt() + &block("m1", 1)));
    fixture.end(&space, "e1", "c1", true).await;
    let restarted = fixture.restarted();
    restarted.ask(space.clone(), Cause::Started);
    read(&fixture, &restarted, &mut Readings::default()).await;
    assert_eq!(told(&fixture).await, [told_as("s1", "m1", 1, 11)]);
}

#[tokio::test]
async fn a_start_leaves_open_the_response_of_an_agent_that_may_run() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    let transcript = fixture.transcript("c1");
    append(&transcript, &(prompt() + &block("m1", 1)));
    let restarted = fixture.restarted();
    let mut readings = Readings::default();
    restarted.ask(space.clone(), Cause::Started);
    read(&fixture, &restarted, &mut readings).await;
    assert_eq!(told(&fixture).await, []);
    append(&transcript, &block("m1", 2));
    let execution = Some(ExecutionId::from("e1"));
    restarted.turn_ended(space.clone(), execution, UnixTime::now());
    read(&fixture, &restarted, &mut readings).await;
    assert_eq!(told(&fixture).await, [told_as("s1", "m1", 1, 21)]);
}

#[tokio::test]
async fn a_restart_reads_a_response_a_reading_left_open() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    append(&fixture.transcript("c1"), &(prompt() + &block("m1", 1)));
    let restarted = fixture.restarted();
    restarted.ask(space.clone(), Cause::Started);
    read(&fixture, &restarted, &mut Readings::default()).await;
    fixture.end(&space, "e1", "c1", false).await;
    let again = fixture.restarted();
    again.ask(space.clone(), Cause::Started);
    read(&fixture, &again, &mut Readings::default()).await;
    assert_eq!(told(&fixture).await, [told_as("s1", "m1", 1, 11)]);
}

#[tokio::test]
async fn a_reading_before_a_removal_records_what_the_ended_agent_left() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    append(&fixture.transcript("c1"), &(prompt() + &block("m1", 1)));
    fixture.end(&space, "e1", "c1", true).await;
    tokio::select! {
        biased;
        () = fixture.meter.run(&fixture.daemon) => unreachable!("the reading loop runs until dropped"),
        () = fixture.meter.read_now(space.clone()) => {}
    }
    assert_eq!(told(&fixture).await, [told_as("s1", "m1", 1, 11)]);
}

#[tokio::test]
async fn a_reading_before_a_removal_without_a_reading_loop_returns_at_once() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.meter.read_now(space).await;
    assert_eq!(told(&fixture).await, []);
}

#[tokio::test]
async fn a_reading_asked_for_first_comes_before_those_asked_for_already() {
    let fixture = Fixture::new().await;
    for space in ["s1", "s2"] {
        fixture.meter.ask(SpaceId::from(space), Cause::Started);
    }
    let first = fixture.meter.next_asked().map(|asked| asked.space);
    fixture
        .meter
        .ask_first(SpaceId::from("s3"), oneshot::channel().0);
    let rest: Vec<_> = std::iter::from_fn(|| fixture.meter.next_asked())
        .map(|asked| asked.space.to_string())
        .collect();
    assert_eq!(first, Some(SpaceId::from("s1")));
    assert_eq!(rest, ["s3", "s2"]);
}

#[tokio::test]
async fn a_session_served_over_acp_leaves_the_spaces_other_sessions_read() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    let acp = (crate::stand_in::ACP_AGENT, "e1");
    fixture.report_by(&space, acp, "a1", false);
    append(&fixture.transcript("c1"), &(prompt() + &block("m1", 1)));
    let execution = Some(ExecutionId::from("e1"));
    (fixture.meter).turn_ended(space.clone(), execution, UnixTime::now());
    read(&fixture, &fixture.meter, &mut Readings::default()).await;
    assert_eq!(told(&fixture).await, [told_as("s1", "m1", 1, 11)]);
}

#[tokio::test]
async fn a_reading_before_a_removal_waits_for_a_loop_about_to_run() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    append(&fixture.transcript("c1"), &(prompt() + &block("m1", 1)));
    fixture.end(&space, "e1", "c1", true).await;
    fixture.meter.serve();
    tokio::select! {
        biased;
        () = fixture.meter.read_now(space.clone()) => {}
        () = fixture.meter.run(&fixture.daemon) => unreachable!("the reading loop runs until dropped"),
    }
    assert_eq!(told(&fixture).await, [told_as("s1", "m1", 1, 11)]);
}

/// A reply of the agent whose record names no usage, as after a change of
/// its tool's session format.
fn reply_without_usage(id: &str) -> String {
    let message = json!({
        "id": id,
        "model": "claude-opus-5-5",
        "content": [{"type": "text", "text": "working"}],
    });
    line(&json!({"type": "assistant", "message": message}))
}

/// The messages of the user's alerts.
fn users_alerts(fixture: &Fixture) -> Vec<String> {
    let state = fixture.store.state();
    let alerts = shoal_daemon_base::alerts::of_recipient(&state, None);
    (alerts.into_iter())
        .map(|kept| kept.message().to_owned())
        .collect()
}

/// End the turn of the agent `execution` of the space `space`, and read it.
async fn end_turn(fixture: &Fixture, readings: &mut Readings, space: &SpaceId, execution: &str) {
    (fixture.meter).turn_ended(
        space.clone(),
        Some(ExecutionId::from(execution)),
        UnixTime::now(),
    );
    fixture.meter.read_asked(&fixture.daemon, readings).await;
}

#[tokio::test]
async fn sessions_without_usage_alert_the_user_once_for_their_tool_version() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    let mut readings = Readings::default();
    fixture.runs(&space, "e1", "c1").await;
    append(
        &fixture.transcript("c1"),
        &(prompt() + &reply_without_usage("m1")),
    );
    end_turn(&fixture, &mut readings, &space, "e1").await;
    fixture.runs(&space, "e2", "c2").await;
    append(
        &fixture.transcript("c2"),
        &(prompt() + &reply_without_usage("m2")),
    );
    end_turn(&fixture, &mut readings, &space, "e2").await;
    let alerts = users_alerts(&fixture);
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(alerts[0].contains("Session c1 of claude"), "{}", alerts[0]);
}

#[tokio::test]
async fn a_session_with_usage_alerts_nobody() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    let mut readings = Readings::default();
    fixture.runs(&space, "e1", "c1").await;
    append(&fixture.transcript("c1"), &(prompt() + &block("m1", 1)));
    end_turn(&fixture, &mut readings, &space, "e1").await;
    assert_eq!(users_alerts(&fixture), Vec::<String>::new());
}

#[tokio::test]
async fn a_restart_judges_only_what_the_session_gained_since_its_last_reading() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    let transcript = fixture.transcript("c1");
    append(&transcript, &(prompt() + &block("m1", 1)));
    end_turn(&fixture, &mut Readings::default(), &space, "e1").await;
    append(&transcript, &(prompt() + &reply_without_usage("m2")));
    let restarted = fixture.restarted();
    restarted.turn_ended(
        space.clone(),
        Some(ExecutionId::from("e1")),
        UnixTime::now(),
    );
    (restarted)
        .read_asked(&fixture.daemon, &mut Readings::default())
        .await;
    let alerts = users_alerts(&fixture);
    assert_eq!(alerts.len(), 1, "{alerts:?}");
}

type Summaries = std::collections::BTreeMap<Group, Summary>;

/// The summaries the store holds, and those its usage records make at once.
async fn summaries(fixture: &Fixture) -> (Summaries, Summaries) {
    let query = Query {
        class: Some(EntryClass::Usage),
        ..Query::after(Sequence::START, 1_000)
    };
    let entries = (fixture.store)
        .read_log(move |db| log::entries(db, &query))
        .await
        .unwrap();
    let made: Vec<Made> = (entries.into_iter())
        .map(|entry| Made {
            at: entry.header.at,
            usage: entry.body.unwrap().decode().unwrap(),
        })
        .collect();
    let by_group = |summary: &Summary| (summary.group.clone(), summary.clone());
    let state = fixture.store.state();
    let kept = state.all::<SummaryKind>().map(by_group).collect();
    let recorded = counted(|_| None, &made).iter().map(by_group).collect();
    (kept, recorded)
}

#[tokio::test]
async fn each_reading_brings_the_summaries_up_to_date() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    let transcript = fixture.transcript("c1");
    let mut readings = Readings::default();
    for (id, block_number) in [("m1", 1), ("m2", 3)] {
        append(&transcript, &(prompt() + &block(id, block_number)));
        end_turn(&fixture, &mut readings, &space, "e1").await;
        let (kept, recorded) = summaries(&fixture).await;
        assert_eq!(kept, recorded);
    }
    let (kept, _) = summaries(&fixture).await;
    let responses: u64 = kept.values().map(|summary| summary.responses).sum();
    assert_eq!(responses, 2);
}

#[tokio::test]
async fn a_start_counts_the_records_the_summaries_do_not() {
    let fixture = Fixture::new().await;
    let made: Vec<Made> = (crate::record::tests::samples().into_iter())
        .map(|usage| Made {
            at: UnixTime::from_seconds(1_797_001_200),
            usage,
        })
        .collect();
    let space = SpaceId::from("space");
    (fixture.store)
        .write(move |tx| entries::append(tx, &space, &made))
        .await
        .unwrap();
    fixture.meter.summarize().await;
    let (kept, recorded) = summaries(&fixture).await;
    assert!(!kept.is_empty());
    assert_eq!(kept, recorded);
}

#[tokio::test]
async fn each_response_keeps_the_claude_version_that_wrote_it() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    let transcript = fixture.transcript("c1");
    for (id, version) in [("m1", "2.3.1"), ("m2", "2.3.2")] {
        let mut record: Value = serde_json::from_str(&block(id, 1)).unwrap();
        record["version"] = json!(version);
        append(&transcript, &line(&record));
    }
    end_turn(&fixture, &mut Readings::default(), &space, "e1").await;
    let records = recorded(&fixture).await;
    let versions: Vec<_> = records
        .iter()
        .map(|(_, usage)| usage.tool.version.as_deref())
        .collect();
    assert_eq!(versions, [Some("2.3.1"), Some("2.3.2")]);
}

async fn launch_account(
    fixture: &Fixture,
    space: &SpaceId,
    execution: &str,
    account: Option<Account>,
) {
    let space = space.clone();
    let id = ExecutionId::from(execution);
    fixture
        .store
        .write(move |tx| {
            crate::record_account(tx, &space, &id, account);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn startup_records_each_ended_executions_account_after_the_space_forgets_it() {
    use std::collections::BTreeMap;

    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    let mut expected = BTreeMap::new();
    for (execution, session, login) in [("e1", "c1", Login::ApiKey), ("e2", "c2", Login::Gateway)] {
        fixture.runs(&space, execution, session).await;
        let account = Account::new(login, execution);
        expected.insert(ExecutionId::from(execution), account.clone());
        launch_account(&fixture, &space, execution, account).await;
        append(&fixture.transcript(session), &block(session, 1));
        fixture.end(&space, execution, session, true).await;
    }

    let restarted = fixture.restarted();
    restarted.ask(space, Cause::Started);
    restarted
        .read_asked(&fixture.daemon, &mut Readings::default())
        .await;
    let accounts: BTreeMap<_, _> = recorded(&fixture)
        .await
        .into_iter()
        .map(|(_, usage)| (usage.execution, usage.account))
        .collect();
    assert_eq!(accounts, expected);
}

#[tokio::test]
async fn an_in_place_restore_without_a_login_clears_the_previous_gateway_account() {
    let fixture = Fixture::new().await;
    let space = fixture.space("s1", "worker").await;
    fixture.runs(&space, "e1", "c1").await;
    let transcript = fixture.transcript("c1");
    let mut readings = Readings::default();
    let gateway = Account::new(Login::Gateway, "work");
    for (id, account) in [("m1", gateway.clone()), ("m2", None)] {
        launch_account(&fixture, &space, "e1", account).await;
        append(&transcript, &(prompt() + &block(id, 1)));
        end_turn(&fixture, &mut readings, &space, "e1").await;
    }
    let accounts: Vec<_> = recorded(&fixture)
        .await
        .into_iter()
        .map(|(_, usage)| usage.account)
        .collect();
    assert_eq!(accounts, [gateway, None]);
}
