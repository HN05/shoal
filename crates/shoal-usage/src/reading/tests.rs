use agent_sessions::Body;

use super::*;

mod properties;

const MAIN: &str = "s.jsonl";
const SUBAGENT: &str = "s/subagents/agent-a1.jsonl";

fn event(file: &str, kind: EventKind) -> Event {
    Event {
        file: PathBuf::from(file),
        offset: 0,
        timestamp: Some("2026-11-26T12:00:00Z".to_owned()),
        kind,
    }
}

fn prompt() -> Event {
    let text = "go".to_owned();
    event(MAIN, EventKind::UserMessage { text })
}

fn call(id: &str) -> Event {
    call_in(MAIN, id)
}

fn call_in(file: &str, id: &str) -> Event {
    let input = Body::Inline {
        value: serde_json::Value::Null,
    };
    let (id, name) = (id.to_owned(), "Agent".to_owned());
    event(file, EventKind::ToolCall { id, name, input })
}

fn subagent(call: &str) -> Event {
    started_in(MAIN, "a1", call, SUBAGENT)
}

/// The start of the subagent `id`, which writes `file`, by `call`, as
/// `teller` tells it.
fn started_in(teller: &str, id: &str, call: &str, file: &str) -> Event {
    let kind = EventKind::Subagent {
        id: id.to_owned(),
        tool_call: Some(call.to_owned()),
        name: None,
        transcript: Some(PathBuf::from(file)),
        described: false,
    };
    event(teller, kind)
}

fn usage(file: &str, response: Option<&str>, output: u64) -> Event {
    let usage = TokenUsage {
        response: response.map(str::to_owned),
        output,
        ..TokenUsage::default()
    };
    event(file, EventKind::Usage(usage))
}

/// Each response in a line: its agent, turn, ID and output.
fn lines(responses: &[Response]) -> Vec<String> {
    (responses.iter())
        .map(|response| {
            let usage = &response.usage;
            format!(
                "{:?} turn {:?}: {:?} out {}",
                response.agent, response.turn, usage.response, usage.output
            )
        })
        .collect()
}

fn read_all(events: &[Event]) -> Vec<String> {
    let mut counted = Counted::default();
    let mut reading = Reading::new(PathBuf::from(MAIN));
    let mut responses = reading.read(events, &mut counted);
    responses.extend(reading.finish(&mut counted));
    lines(&responses)
}

#[test]
fn a_response_reported_on_each_block_counts_once_with_its_latest_report() {
    let events = [
        prompt(),
        usage(MAIN, Some("m1"), 3),
        usage(MAIN, Some("m1"), 9),
        usage(MAIN, Some("m2"), 4),
    ];
    let mut counted = Counted::default();
    let mut reading = Reading::new(PathBuf::from(MAIN));
    let read = reading.read(&events, &mut counted);
    assert_eq!(lines(&read), ["Main turn Some(1): Some(\"m1\") out 9"]);
    let settled = reading.settle(&mut counted);
    assert_eq!(lines(&settled), ["Main turn Some(1): Some(\"m2\") out 4"]);
}

#[test]
fn responses_answer_the_turn_of_the_prompts_before_them() {
    let events = [
        usage(MAIN, Some("m0"), 1),
        prompt(),
        usage(MAIN, Some("m1"), 1),
        prompt(),
        usage(MAIN, Some("m2"), 1),
    ];
    assert_eq!(
        read_all(&events),
        [
            "Main turn Some(0): Some(\"m0\") out 1",
            "Main turn Some(1): Some(\"m1\") out 1",
            "Main turn Some(2): Some(\"m2\") out 1",
        ]
    );
}

#[test]
fn a_subagents_responses_answer_the_turn_of_the_call_that_started_it() {
    let events = [
        prompt(),
        call("c1"),
        subagent("c1"),
        prompt(),
        usage(SUBAGENT, Some("s1"), 2),
    ];
    assert_eq!(
        read_all(&events),
        ["Subagent { id: Some(\"a1\") } turn Some(1): Some(\"s1\") out 2"]
    );
}

#[test]
fn a_subagent_file_read_before_its_call_waits_for_the_call() {
    let events = [
        usage(SUBAGENT, Some("s1"), 2),
        subagent("c1"),
        prompt(),
        prompt(),
        call("c1"),
    ];
    let mut counted = Counted::default();
    let mut reading = Reading::new(PathBuf::from(MAIN));
    assert_eq!(reading.read(&events[..4], &mut counted), []);
    assert_eq!(reading.settle(&mut counted), []);
    reading.read(&events[4..], &mut counted);
    assert_eq!(
        lines(&reading.settle(&mut counted)),
        ["Subagent { id: Some(\"a1\") } turn Some(2): Some(\"s1\") out 2"]
    );
}

const NESTED: &str = "s/subagents/agent-a2.jsonl";

/// A subagent started by the subagent of the first turn, which reports
/// after the main agent's second prompt.
fn nested() -> Vec<Event> {
    vec![
        prompt(),
        call("c1"),
        subagent("c1"),
        call_in(SUBAGENT, "c2"),
        started_in(SUBAGENT, "a2", "c2", NESTED),
        prompt(),
        usage(NESTED, Some("n1"), 3),
    ]
}

#[test]
fn a_subagent_a_subagent_started_answers_the_turn_of_the_first_call() {
    assert_eq!(
        read_all(&nested()),
        ["Subagent { id: Some(\"a2\") } turn Some(1): Some(\"n1\") out 3"]
    );
}

#[test]
fn a_nested_subagent_read_before_its_parents_start_waits_for_it() {
    let events = [
        call_in(SUBAGENT, "c2"),
        started_in(SUBAGENT, "a2", "c2", NESTED),
        usage(NESTED, Some("n1"), 3),
        prompt(),
        call("c1"),
        subagent("c1"),
        prompt(),
    ];
    assert_eq!(
        read_all(&events),
        ["Subagent { id: Some(\"a2\") } turn Some(1): Some(\"n1\") out 3"]
    );
}

#[test]
fn a_subagent_whose_call_never_comes_counts_at_the_end_without_a_turn() {
    let events = [
        usage("other.jsonl", Some("o1"), 1),
        usage(SUBAGENT, None, 2),
        subagent("c9"),
    ];
    assert_eq!(
        read_all(&events),
        [
            "Subagent { id: Some(\"a1\") } turn None: None out 2",
            "Subagent { id: None } turn None: Some(\"o1\") out 1",
        ]
    );
}

#[test]
fn a_response_the_space_counted_counts_no_more() {
    let mut counted = Counted::default();
    let mut parent = Reading::new(PathBuf::from(MAIN));
    let first = parent.read(&[prompt(), usage(MAIN, Some("m1"), 1)], &mut counted);
    assert_eq!(first, []);
    assert_eq!(parent.finish(&mut counted).len(), 1);
    let mut fork = Reading::new(PathBuf::from("fork.jsonl"));
    let copied = [
        usage("fork.jsonl", Some("m1"), 1),
        usage("fork.jsonl", Some("f1"), 2),
    ];
    let mut read = fork.read(&copied, &mut counted);
    read.extend(fork.finish(&mut counted));
    assert_eq!(lines(&read), ["Main turn Some(0): Some(\"f1\") out 2"]);
}

#[test]
fn a_response_without_an_id_counts_each_time_it_is_reported() {
    let events = [usage(MAIN, None, 1), usage(MAIN, None, 1)];
    assert_eq!(read_all(&events).len(), 2);
}

#[test]
fn a_response_takes_the_time_of_its_last_report() {
    let mut later = usage(MAIN, Some("m1"), 2);
    later.timestamp = Some("2026-11-26T12:00:05Z".to_owned());
    let mut counted = Counted::default();
    let mut reading = Reading::new(PathBuf::from(MAIN));
    reading.read(&[usage(MAIN, Some("m1"), 1), later], &mut counted);
    let at = (reading.finish(&mut counted).first()).and_then(|response| response.at);
    assert_eq!(at, Some(UnixTime::from_seconds(1_795_694_405)));
}

#[test]
fn a_turns_end_leaves_a_subagents_response_open() {
    let mut counted = Counted::default();
    let mut reading = Reading::new(PathBuf::from(MAIN));
    let events = [
        prompt(),
        call("c1"),
        subagent("c1"),
        usage(MAIN, Some("m1"), 1),
        usage(SUBAGENT, Some("a1"), 2),
    ];
    assert_eq!(reading.read(&events, &mut counted), []);
    let ended = UnixTime::from_seconds(4_000_000_000);
    let settled = reading.settle_until(ended, &mut counted);
    assert_eq!(lines(&settled), ["Main turn Some(1): Some(\"m1\") out 1"]);
    let later = reading.read(&[usage(SUBAGENT, Some("a1"), 5)], &mut counted);
    assert_eq!(later, []);
    assert_eq!(
        lines(&reading.finish(&mut counted)),
        ["Subagent { id: Some(\"a1\") } turn Some(1): Some(\"a1\") out 5"]
    );
}
