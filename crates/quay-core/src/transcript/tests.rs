mod properties;

use agent_sessions::{EventKind, PAGE, Page};
use serde_json::json;

use super::{EntryKind, Transcript};
use crate::fixtures::{
    SESSION_FILE, answered, called, prompted, replied, session_events, session_events_from,
    session_events_of, session_page,
};

/// The pages before what `transcript` holds of its files.
fn earlier_pages(transcript: &Transcript) -> Vec<Page> {
    transcript.earlier().map(|earlier| earlier.page).collect()
}

fn kinds(transcript: &Transcript) -> Vec<&EntryKind> {
    transcript.entries().map(|entry| &entry.kind).collect()
}

fn of(events: Vec<serde_json::Value>) -> Transcript {
    let mut transcript = Transcript::default();
    transcript.apply(session_events(events));
    transcript
}

#[test]
fn a_result_joins_its_call_and_one_without_a_call_makes_no_entry() {
    let transcript = of(vec![
        called("a", "Bash", json!({"command": "ls"})),
        answered("a", "src", true),
        answered("earlier", "lost", false),
    ]);
    let [EntryKind::Call(call)] = kinds(&transcript)[..] else {
        panic!("expected one call: {transcript:?}");
    };
    let result = call.result.as_ref().unwrap();
    assert!(result.failed);
    assert_eq!(call.name, "Bash");
}

#[test]
fn a_file_written_anew_replaces_its_entries_and_keeps_the_other_files() {
    let mut transcript = of(vec![prompted("old")]);
    transcript.apply(session_events_of(
        "/sessions/two.jsonl",
        vec![replied("kept")],
    ));
    let mut anew = session_events(vec![prompted("new")]);
    anew.reset = true;
    transcript.apply(anew);
    assert_eq!(
        kinds(&transcript),
        [
            &EntryKind::Prompt("new".to_owned()),
            &EntryKind::Reply("kept".to_owned())
        ]
    );
}

#[test]
fn a_subagents_file_tells_nothing_of_the_agents_own_work() {
    let side = "/sessions/side.jsonl";
    let mut transcript = Transcript::default();
    transcript.apply(session_events_of(side, vec![replied("the subagent's")]));
    let mut own = session_events(vec![replied("starts it"), replied("the agent's")]);
    own.events[0].kind = EventKind::Subagent {
        id: "s".to_owned(),
        tool_call: None,
        name: None,
        transcript: Some(side.into()),
        described: false,
    };
    transcript.apply(own);
    assert_eq!(
        kinds(&transcript),
        [&EntryKind::Reply("the agent's".to_owned())]
    );
}

#[test]
fn a_record_without_a_time_takes_the_last_one_stated() {
    let mut timed = prompted("first");
    timed["timestamp"] = json!("2026-01-02T03:04:05Z");
    let transcript = of(vec![timed, replied("second")]);
    let times: Vec<_> = transcript.entries().map(|entry| entry.at).collect();
    assert!(times[0].is_some());
    assert_eq!(times[0], times[1]);
}

#[test]
fn the_entries_of_one_record_have_keys_of_their_own() {
    let mut events = session_events(vec![replied("one"), replied("two")]);
    events.events[1].offset = events.events[0].offset;
    let mut transcript = Transcript::default();
    transcript.apply(events);
    let keys: Vec<_> = transcript
        .entries()
        .map(|entry| entry.key.as_str())
        .collect();
    assert_eq!(
        keys,
        [
            format!("session:{SESSION_FILE}:0:0"),
            format!("session:{SESSION_FILE}:0:1")
        ]
    );
}

#[test]
fn the_usage_is_that_of_the_latest_response() {
    let usage = |input: u64| {
        json!({"type": "usage", "input": input, "cache_read": 0, "cache_write": 0,
            "cache_write_1h": 0, "output": 1, "reasoning": 0})
    };
    let transcript = of(vec![usage(10), replied("text"), usage(20)]);
    assert_eq!(transcript.usage().map(|usage| usage.input), Some(20));
    assert_eq!(kinds(&transcript).len(), 1);
}

#[test]
fn an_earlier_page_goes_before_what_it_holds_and_its_calls_take_their_results() {
    let mut transcript = Transcript::default();
    transcript.apply(session_events_from(
        SESSION_FILE,
        PAGE + 500,
        vec![answered("a", "src", false), replied("end")],
    ));
    assert_eq!(earlier_pages(&transcript), [Page(0)]);
    let page = vec![prompted("start"), called("a", "Bash", json!({}))];
    transcript.prepend(session_page(SESSION_FILE, 0, page));
    let [
        EntryKind::Prompt(prompt),
        EntryKind::Call(call),
        EntryKind::Reply(reply),
    ] = &kinds(&transcript)[..]
    else {
        panic!("expected the page's entries, then the held one: {transcript:?}");
    };
    assert_eq!((prompt.as_str(), reply.as_str()), ("start", "end"));
    assert!(call.result.is_some(), "{call:?}");
    assert_eq!(earlier_pages(&transcript), []);
}

#[test]
fn a_result_after_an_earlier_page_still_joins_the_pages_call() {
    let mut transcript = Transcript::default();
    transcript.apply(session_events_from(
        SESSION_FILE,
        PAGE,
        vec![replied("end")],
    ));
    let page = vec![called("a", "Bash", json!({}))];
    transcript.prepend(session_page(SESSION_FILE, 0, page));
    transcript.apply(session_events_from(
        SESSION_FILE,
        PAGE + 100,
        vec![answered("a", "src", false)],
    ));
    let [EntryKind::Call(call), EntryKind::Reply(_)] = &kinds(&transcript)[..] else {
        panic!("expected the call, then the reply: {transcript:?}");
    };
    assert!(call.result.is_some(), "{call:?}");
}

#[test]
fn only_the_page_before_what_it_holds_of_the_same_file_is_taken() {
    let mut transcript = Transcript::default();
    transcript.apply(session_events_from(
        SESSION_FILE,
        2 * PAGE,
        vec![replied("end")],
    ));
    transcript.prepend(session_page(SESSION_FILE, 0, vec![prompted("too early")]));
    let mut anew = session_page(SESSION_FILE, 1, vec![prompted("another file's")]);
    anew.identity.inode += 1;
    transcript.prepend(anew);
    assert_eq!(kinds(&transcript), [&EntryKind::Reply("end".to_owned())]);
    assert_eq!(earlier_pages(&transcript), [Page(1)]);
    transcript.prepend(session_page(SESSION_FILE, 1, Vec::new()));
    assert_eq!(earlier_pages(&transcript), [Page(0)]);
}

#[test]
fn a_file_held_from_its_start_and_a_subagents_file_have_no_earlier_part() {
    let side = "/sessions/side.jsonl";
    let mut own = session_events(vec![replied("starts it")]);
    own.events[0].kind = EventKind::Subagent {
        id: "s".to_owned(),
        tool_call: None,
        name: None,
        transcript: Some(side.into()),
        described: false,
    };
    let mut transcript = Transcript::default();
    transcript.apply(own);
    transcript.apply(session_events_from(side, PAGE, vec![replied("its own")]));
    assert_eq!(earlier_pages(&transcript), []);
}

#[test]
fn events_that_start_past_what_it_holds_of_a_file_replace_it() {
    let mut transcript = of(vec![prompted("start"), replied("then")]);
    transcript.apply(session_events_from(
        SESSION_FILE,
        200,
        vec![replied("next")],
    ));
    assert_eq!(kinds(&transcript).len(), 3, "{transcript:?}");
    transcript.apply(session_events_from(
        SESSION_FILE,
        3 * PAGE,
        vec![replied("much later")],
    ));
    assert_eq!(
        kinds(&transcript),
        [&EntryKind::Reply("much later".to_owned())]
    );
    assert_eq!(earlier_pages(&transcript), [Page(2)]);
}
