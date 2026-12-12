use std::{fs::OpenOptions, io::Write as _};

use serde_json::{Value, json};
use shoal_ids::{agent_session_ids::AgentSessionId, execution_ids::ExecutionId};
use shoal_protocol::{integrations::IntegrationKind, transcripts::SessionFiles as Listed};
use shoal_time::UnixTime;

use super::*;
use crate::record::{Agent, Tool};

const MAIN: &str = "project/s1.jsonl";
const SUBAGENT: &str = "project/s1/subagents/agent-a1.jsonl";

const LATER: UnixTime = UnixTime::from_seconds(4_000_000_000);

fn line(record: &Value) -> String {
    format!("{record}\n")
}

fn prompt() -> String {
    line(&json!({"type": "user", "message": {"role": "user", "content": "go"}}))
}

fn block(id: Option<&str>, block: u64) -> String {
    line(&report(id, block))
}

fn report(id: Option<&str>, block: u64) -> Value {
    let usage = json!({"input_tokens": 5, "output_tokens": block * 10 + 1});
    let mut message = json!({
        "model": "claude-opus-5-5",
        "content": [{"type": "text", "text": "working"}],
        "usage": usage,
    });
    if let Some(id) = id {
        message["id"] = json!(id);
    }
    json!({"type": "assistant", "message": message})
}

fn block_at(id: &str, block: u64, at: &str) -> String {
    let mut record = report(Some(id), block);
    record["timestamp"] = json!(at);
    line(&record)
}

fn source() -> Source {
    Source {
        machine: None,
        execution: ExecutionId::from("e1"),
        session: AgentSessionId::from("s1"),
        tool: Tool {
            name: "claude".to_owned(),
            version: None,
        },
        mode: "worker".to_owned(),
        origin: None,
        account: None,
    }
}

fn store(kind: IntegrationKind) -> &'static dyn transcripts::Store {
    transcripts::store(kind).expect("Shoal keeps the tool's sessions")
}

struct Directory(tempfile::TempDir);

impl Directory {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(directory.path().join("project/s1/subagents")).unwrap();
        Self(directory)
    }

    fn append_to(&self, file: &str, text: &str) {
        let path = self.0.path().join(file);
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn append(&self, text: &str) {
        self.append_to(MAIN, text);
    }

    fn found(&self, files: &[&str]) -> Found {
        Found {
            directory: self.0.path().to_owned(),
            files: Listed {
                transcript: Some(PathBuf::from(files[0])),
                files: files.iter().map(PathBuf::from).collect(),
            },
        }
    }

    fn reading(&self, recorded: BTreeMap<PathBuf, Recorded>) -> SessionFiles {
        let listed = (
            store(IntegrationKind::Claude),
            self.found(&[MAIN]),
            MAIN.into(),
        );
        SessionFiles::new(listed, source(), recorded)
    }
}

fn told(responses: &[Response]) -> Vec<(Option<String>, Option<u32>, u64)> {
    (responses.iter())
        .map(|response| {
            let usage = &response.usage;
            (usage.response.clone(), response.turn, usage.output)
        })
        .collect()
}

#[test]
fn a_turn_counts_each_response_once_at_its_last_report() -> Result<()> {
    let directory = Directory::new();
    directory.append(&(prompt() + &block(Some("m1"), 1) + &block(Some("m1"), 2)));
    let mut counted = Counted::default();
    let advanced = directory
        .reading(BTreeMap::new())
        .advance(Step::Read, &mut counted)?;
    assert_eq!(told(&advanced.responses), []);
    let reading = advanced.reading.expect("a read keeps the reading");
    directory.append(&(block(Some("m1"), 3) + &block(Some("m2"), 1)));
    let advanced = reading.advance(Step::Settle { ended: LATER }, &mut counted)?;
    assert_eq!(
        told(&advanced.responses),
        [
            (Some("m1".into()), Some(1), 31),
            (Some("m2".into()), Some(1), 11)
        ]
    );
    Ok(())
}

#[test]
fn a_turns_end_leaves_open_the_responses_reported_after_it() -> Result<()> {
    let directory = Directory::new();
    let first = block_at("m1", 1, "2026-12-10T10:00:00Z");
    let next = prompt() + &block_at("m2", 1, "2026-12-10T10:00:05Z");
    directory.append(&(prompt() + &first + &next));
    let mut counted = Counted::default();
    let ended = UnixTime::from_rfc3339("2026-12-10T10:00:01Z").unwrap();
    let advanced = directory
        .reading(BTreeMap::new())
        .advance(Step::Settle { ended }, &mut counted)?;
    assert_eq!(
        told(&advanced.responses),
        [(Some("m1".into()), Some(1), 11)]
    );
    let reading = advanced.reading.expect("a settled reading is kept");
    directory.append(&block_at("m2", 2, "2026-12-10T10:00:06Z"));
    let advanced = reading.advance(Step::Settle { ended: LATER }, &mut counted)?;
    assert_eq!(
        told(&advanced.responses),
        [(Some("m2".into()), Some(2), 21)]
    );
    Ok(())
}

#[test]
fn a_response_reported_in_the_second_its_turn_ended_waits() -> Result<()> {
    let directory = Directory::new();
    directory.append(&(prompt() + &block_at("m1", 1, "2026-12-10T10:00:01.200Z")));
    let mut counted = Counted::default();
    let ended = UnixTime::from_rfc3339("2026-12-10T10:00:01.900Z").unwrap();
    let advanced = directory
        .reading(BTreeMap::new())
        .advance(Step::Settle { ended }, &mut counted)?;
    assert_eq!(told(&advanced.responses), []);
    let reading = advanced.reading.expect("a settled reading is kept");
    directory.append(&(prompt() + &block_at("m2", 1, "2026-12-10T10:00:02.100Z")));
    let advanced = reading.advance(Step::Read, &mut counted)?;
    assert_eq!(
        told(&advanced.responses),
        [(Some("m1".into()), Some(1), 11)]
    );
    Ok(())
}

#[test]
fn a_reading_ends_where_the_whole_records_it_read_end() -> Result<()> {
    let directory = Directory::new();
    let whole = prompt() + &block(Some("m1"), 1);
    directory.append(&(whole.clone() + "{\"type\":"));
    let advanced = directory
        .reading(BTreeMap::new())
        .advance(Step::Finish, &mut Counted::default())?;
    let recorded = Recorded {
        to: whole.len() as u64,
        unfinished: false,
        held: Vec::new(),
    };
    assert_eq!(
        advanced.ends,
        BTreeMap::from([(PathBuf::from(MAIN), recorded)])
    );
    assert!(advanced.reading.is_none(), "a finished reading is kept");
    Ok(())
}

#[test]
fn a_reading_ends_before_a_report_that_waits_for_its_subagents_turn() -> Result<()> {
    let directory = Directory::new();
    directory.append(&prompt());
    directory.append_to(SUBAGENT, &(prompt() + &block(None, 1)));
    let listed = (
        store(IntegrationKind::Claude),
        directory.found(&[MAIN, SUBAGENT]),
        MAIN.into(),
    );
    let reading = SessionFiles::new(listed, source(), BTreeMap::new());
    let advanced = reading.advance(Step::Read, &mut Counted::default())?;
    let recorded = Recorded {
        to: (prompt() + &block(None, 1)).len() as u64,
        unfinished: true,
        held: vec![prompt().len() as u64],
    };
    assert_eq!(advanced.ends.get(Path::new(SUBAGENT)), Some(&recorded));
    Ok(())
}

#[test]
fn a_finished_reading_counts_nothing_again_after_a_restart() -> Result<()> {
    let directory = Directory::new();
    directory.append(&prompt());
    directory.append_to(SUBAGENT, &(prompt() + &block(None, 1)));
    let listed = || {
        let found = directory.found(&[MAIN, SUBAGENT]);
        (store(IntegrationKind::Claude), found, PathBuf::from(MAIN))
    };
    let mut counted = Counted::default();
    let reading = SessionFiles::new(listed(), source(), BTreeMap::new());
    let finished = reading.advance(Step::Finish, &mut counted)?;
    assert_eq!(told(&finished.responses), [(None, None, 11)]);
    let again = SessionFiles::new(listed(), source(), finished.ends);
    let advanced = again.advance(Step::Finish, &mut counted)?;
    assert_eq!(told(&advanced.responses), []);
    Ok(())
}

#[test]
fn a_reading_after_a_restart_counts_nothing_an_earlier_one_counted() -> Result<()> {
    let directory = Directory::new();
    directory.append(&(prompt() + &block(Some("m1"), 1) + &block(None, 1)));
    let mut counted = Counted::default();
    let settle = Step::Settle { ended: LATER };
    let first = directory
        .reading(BTreeMap::new())
        .advance(settle, &mut counted)?;
    assert_eq!(told(&first.responses).len(), 2);
    directory.append(&(prompt() + &block(None, 2)));
    let again = directory
        .reading(first.ends)
        .advance(settle, &mut counted)?;
    assert_eq!(told(&again.responses), [(None, Some(2), 21)]);
    Ok(())
}

#[test]
fn a_file_written_anew_is_read_from_its_first_prompt() -> Result<()> {
    let directory = Directory::new();
    directory.append(&(prompt() + &block(Some("m1"), 1) + &prompt()));
    let mut counted = Counted::default();
    let settle = Step::Settle { ended: LATER };
    let first = directory
        .reading(BTreeMap::new())
        .advance(settle, &mut counted)?;
    std::fs::write(
        directory.0.path().join(MAIN),
        prompt() + &block(Some("m2"), 1),
    )?;
    let reading = first.reading.expect("a settled reading is kept");
    let again = reading.advance(settle, &mut counted)?;
    assert_eq!(told(&again.responses), [(Some("m2".into()), Some(1), 11)]);
    Ok(())
}

#[test]
fn a_file_written_anew_forgets_what_its_earlier_records_gained() -> Result<()> {
    let directory = Directory::new();
    directory.append(&(prompt() + &block(Some("m1"), 1) + &block(Some("m2"), 1)));
    let mut counted = Counted::default();
    let first = directory
        .reading(BTreeMap::new())
        .advance(Step::Read, &mut counted)?;
    let reply = json!({
        "type": "assistant",
        "message": {"id": "m3", "content": [{"type": "text", "text": "working"}]},
    });
    std::fs::write(directory.0.path().join(MAIN), prompt() + &line(&reply))?;
    let reading = first.reading.expect("a read reading is kept");
    let again = reading.advance(Step::Settle { ended: LATER }, &mut counted)?;
    let gained = again.gained.expect("a turn's end judges the session");
    assert_eq!(
        crate::drift::judge(gained, false),
        crate::drift::Judged::Unmetered { alert: true }
    );
    Ok(())
}

#[test]
fn a_restart_judges_no_response_it_took_up_after_its_first_block() -> Result<()> {
    let directory = Directory::new();
    directory.append(&(prompt() + &block(Some("m1"), 1)));
    let mut counted = Counted::default();
    let first = directory
        .reading(BTreeMap::new())
        .advance(Step::Read, &mut counted)?;
    directory.append(&block(Some("m1"), 1));
    let restarted = directory.reading(first.ends);
    let settled = restarted.advance(Step::Settle { ended: LATER }, &mut counted)?;
    let gained = settled.gained.expect("a turn's end judges the session");
    assert_eq!(
        crate::drift::judge(gained, false),
        crate::drift::Judged::Metered
    );
    Ok(())
}

#[test]
fn a_restart_judges_none_of_a_taken_up_response_over_repeated_turn_ends() -> Result<()> {
    let directory = Directory::new();
    directory.append(&(prompt() + &block(Some("m1"), 1)));
    let mut counted = Counted::default();
    let first = directory
        .reading(BTreeMap::new())
        .advance(Step::Read, &mut counted)?;
    let settle = Step::Settle { ended: LATER };
    directory.append(&block(Some("m1"), 1));
    let settled = directory
        .reading(first.ends)
        .advance(settle, &mut counted)?;
    directory.append(&block(Some("m1"), 1));
    let reading = settled.reading.expect("a settled reading is kept");
    let again = reading.advance(settle, &mut counted)?;
    let gained = again.gained.expect("a turn's end judges the session");
    assert_eq!(
        crate::drift::judge(gained, false),
        crate::drift::Judged::Metered
    );
    Ok(())
}

#[test]
fn a_file_written_anew_counts_its_reports_without_an_id() -> Result<()> {
    let directory = Directory::new();
    let earlier = prompt() + &block(None, 1) + &block(None, 2) + &prompt();
    directory.append(&earlier);
    let mut counted = Counted::default();
    let settle = Step::Settle { ended: LATER };
    let first = directory
        .reading(BTreeMap::new())
        .advance(settle, &mut counted)?;
    assert_eq!(told(&first.responses).len(), 2);
    std::fs::write(directory.0.path().join(MAIN), prompt() + &block(None, 3))?;
    let reading = first.reading.expect("a settled reading is kept");
    let again = reading.advance(settle, &mut counted)?;
    assert_eq!(told(&again.responses), [(None, Some(1), 31)]);
    Ok(())
}

fn rollout(directory: &Directory, thread: &str, records: &[Value]) -> String {
    let file = format!("2026/12/10/rollout-2026-12-10T10-00-00-{thread}.jsonl");
    std::fs::create_dir_all(directory.0.path().join("2026/12/10")).unwrap();
    let text: String = records.iter().map(line).collect();
    directory.append_to(&file, &text);
    file
}

fn codex_usage(response: &str) -> Value {
    json!({
        "type": "token_usage_record",
        "payload": {"response_id": response, "usage": {"input_tokens": 5, "output_tokens": 1}},
    })
}

#[test]
fn a_codex_subagents_own_rollout_is_read_with_its_session() -> Result<()> {
    let directory = Directory::new();
    let started = json!({"type": "event_msg", "payload": {
        "type": "sub_agent_activity",
        "event_id": "e",
        "agent_thread_id": "child",
        "kind": "started",
    }});
    let prompt = json!({"type": "event_msg", "payload": {"type": "user_message", "message": "go"}});
    let main = rollout(&directory, "parent", &[prompt, started, codex_usage("r1")]);
    rollout(&directory, "child", &[codex_usage("r2")]);
    let found = directory.found(&[&main]);
    let listed = (store(IntegrationKind::Codex), found, PathBuf::from(&main));
    let reading = SessionFiles::new(listed, source(), BTreeMap::new());
    let advanced = reading.advance(Step::Finish, &mut Counted::default())?;
    let responses: Vec<_> = (advanced.responses.iter())
        .map(|response| (response.usage.response.clone(), response.agent.clone()))
        .collect();
    let child = Agent::Subagent {
        id: Some("child".to_owned()),
    };
    assert_eq!(
        responses,
        [
            (Some("r2".to_owned()), child),
            (Some("r1".to_owned()), Agent::Main)
        ]
    );
    Ok(())
}

#[test]
fn a_codex_subagents_rollout_written_after_its_start_is_read_later() -> Result<()> {
    let directory = Directory::new();
    let started = json!({"type": "event_msg", "payload": {
        "type": "sub_agent_activity",
        "event_id": "e",
        "agent_thread_id": "late",
        "kind": "started",
    }});
    let main = rollout(&directory, "parent", &[started]);
    let found = directory.found(&[&main]);
    let listed = (store(IntegrationKind::Codex), found, PathBuf::from(&main));
    let mut counted = Counted::default();
    let reading = SessionFiles::new(listed, source(), BTreeMap::new());
    let advanced = reading.advance(Step::Read, &mut counted)?;
    rollout(&directory, "late", &[codex_usage("r1")]);
    let reading = advanced.reading.expect("a read keeps the reading");
    let advanced = reading.advance(Step::Finish, &mut counted)?;
    let responses: Vec<_> = (advanced.responses.iter())
        .map(|response| (response.usage.response.clone(), response.agent.clone()))
        .collect();
    let late = Agent::Subagent {
        id: Some("late".to_owned()),
    };
    assert_eq!(responses, [(Some("r1".to_owned()), late)]);
    Ok(())
}

#[test]
fn a_file_written_anew_shorter_after_a_restart_counts_its_reports() -> Result<()> {
    let directory = Directory::new();
    let earlier = prompt() + &block(None, 1) + &block(None, 2) + &block(None, 3);
    directory.append(&earlier);
    let mut counted = Counted::default();
    let settle = Step::Settle { ended: LATER };
    let first = directory
        .reading(BTreeMap::new())
        .advance(settle, &mut counted)?;
    std::fs::write(directory.0.path().join(MAIN), prompt() + &block(None, 4))?;
    let again = directory
        .reading(first.ends)
        .advance(settle, &mut counted)?;
    assert_eq!(told(&again.responses), [(None, Some(1), 41)]);
    Ok(())
}

#[test]
fn a_file_written_anew_below_a_partial_line_counts_its_reports_without_an_id() -> Result<()> {
    let directory = Directory::new();
    let whole = prompt() + &block(None, 1) + &block(None, 2);
    directory.append(&(whole.clone() + &"x".repeat(200)));
    let mut counted = Counted::default();
    let settle = Step::Settle { ended: LATER };
    let first = directory
        .reading(BTreeMap::new())
        .advance(settle, &mut counted)?;
    assert_eq!(told(&first.responses).len(), 2);
    let anew = prompt() + &block(None, 3) + &block(None, 4);
    assert!(
        anew.len() >= whole.len(),
        "the new file outlasts the old whole records"
    );
    std::fs::write(directory.0.path().join(MAIN), anew)?;
    let reading = first.reading.expect("a settled reading is kept");
    let again = reading.advance(settle, &mut counted)?;
    assert_eq!(
        told(&again.responses),
        [(None, Some(1), 31), (None, Some(1), 41)]
    );
    Ok(())
}
