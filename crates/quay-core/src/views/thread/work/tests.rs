use agent_sessions::Body;
use serde_json::{Value, json};

use super::{Detail, DetailTone, Showing, Work, WorkState, of_calls};
use crate::{
    transcript::{Call, CallResult},
    views::thread::plan::StepState,
};

const SHOWING: Showing<'static> = Showing {
    session_goes_on: false,
    directory: "/work/app",
};

fn call(input: Value) -> Call {
    Call {
        name: "Tool".to_owned(),
        input: Body::Inline { value: input },
        result: None,
    }
}

fn answered(input: Value, output: &str, failed: bool) -> Call {
    let output = Body::Inline {
        value: json!(output),
    };
    Call {
        result: Some(CallResult { output, failed }),
        ..call(input)
    }
}

fn works(calls: &[Call]) -> Vec<Work> {
    of_calls(&calls.iter().collect::<Vec<_>>(), SHOWING)
}

fn one(call: Call) -> Work {
    let [work] = &works(&[call])[..] else {
        panic!("expected one work item");
    };
    work.clone()
}

fn texts(work: &Work) -> Vec<&str> {
    (work.details.iter())
        .map(|detail| detail.text.as_str())
        .collect()
}

#[test]
fn calls_that_only_look_form_one_item_until_the_agent_acts() {
    let done = |input| answered(input, "", false);
    let shown = works(&[
        done(json!({"pattern": "set_cookie", "path": "/work/app/crates"})),
        done(json!({"file_path": "/work/app/src/cookie.rs"})),
        done(json!({"file_path": "/work/app/src/login.rs"})),
        done(json!({"pattern": "Path"})),
        done(json!({"command": "ls"})),
        done(json!({"file_path": "/etc/hosts"})),
    ]);
    let said: Vec<_> = (shown.iter())
        .map(|work| (work.verb.as_str(), work.subject.as_str(), texts(work)))
        .collect();
    assert_eq!(
        said,
        [
            (
                "Explored",
                "",
                vec![
                    "Search set_cookie in crates",
                    "Read cookie.rs, login.rs",
                    "Search Path"
                ]
            ),
            ("Ran", "ls", vec![]),
            ("Explored", "", vec!["Read hosts"]),
        ]
    );
}

#[test]
fn a_call_runs_until_its_tool_answers_or_the_session_goes_on_without_it() {
    let command = json!({"command": "cargo test"});
    let running = one(call(command.clone()));
    assert_eq!(
        (running.state, running.verb.as_str()),
        (WorkState::Running, "Running")
    );
    let failed = one(answered(command.clone(), "error", true));
    assert_eq!(
        (failed.state, failed.verb.as_str()),
        (WorkState::Failed, "Ran")
    );
    let gone_on = Showing {
        session_goes_on: true,
        ..SHOWING
    };
    let interrupted = &of_calls(&[&call(command)], gone_on)[0];
    assert_eq!(interrupted.state, WorkState::Done);
}

#[test]
fn a_group_runs_while_one_of_its_calls_does_and_fails_only_when_all_did() {
    let read = json!({"file_path": "a.rs"});
    let state = |calls: &[Call]| works(calls)[0].state;
    let failed = || answered(read.clone(), "no such file", true);
    assert_eq!(state(&[failed(), call(read.clone())]), WorkState::Running);
    assert_eq!(
        state(&[failed(), answered(read.clone(), "", false)]),
        WorkState::Done
    );
    assert_eq!(state(&[failed(), failed()]), WorkState::Failed);
}

#[test]
fn a_long_output_shows_its_first_and_last_lines() {
    let output: Vec<String> = (1..=20).map(|line| format!("line {line}")).collect();
    let ran = one(answered(
        json!({"command": "seq"}),
        &output.join("\n"),
        false,
    ));
    assert_eq!(
        texts(&ran),
        [
            "line 1",
            "line 2",
            "line 3",
            "line 4",
            "… +14 lines",
            "line 19",
            "line 20"
        ]
    );
    let short = one(answered(json!({"command": "seq"}), "a\nb\n", false));
    assert_eq!(texts(&short), ["a", "b"]);
}

#[test]
fn an_output_the_event_holds_only_the_start_of_says_that_more_follows() {
    let mut ran = answered(json!({"command": "cat big"}), "", false);
    ran.result = Some(CallResult {
        output: Body::Preview {
            head: "first\nsecond".to_owned(),
            range: 0..90_000,
        },
        failed: false,
    });
    assert_eq!(texts(&one(ran)), ["first", "second", "…"]);
}

#[test]
fn an_edit_shows_its_file_from_the_agents_directory_with_the_lines_it_changes() {
    let edited = one(answered(
        json!({"file_path": "/work/app/src/a.rs", "old_string": "old", "new_string": "new\nmore"}),
        "ok",
        false,
    ));
    assert_eq!(
        (edited.verb.as_str(), edited.subject.as_str()),
        ("Edited", "src/a.rs (+2 -1)")
    );
    assert_eq!(
        edited.details,
        [
            Detail::new("old", DetailTone::Removed),
            Detail::new("new", DetailTone::Added),
            Detail::new("more", DetailTone::Added),
        ]
    );
}

#[test]
fn a_failed_edit_shows_why_and_a_written_file_its_first_lines() {
    let failed = one(answered(
        json!({"file_path": "a.rs", "old_string": "old", "new_string": "new"}),
        "old_string not found",
        true,
    ));
    assert_eq!(texts(&failed), ["old", "new", "old_string not found"]);
    let content: Vec<String> = (1..=9).map(|line| line.to_string()).collect();
    let wrote = one(call(
        json!({"file_path": "/elsewhere/b.rs", "content": content.join("\n")}),
    ));
    assert_eq!(
        (wrote.verb.as_str(), wrote.subject.as_str()),
        ("Writing", "/elsewhere/b.rs (+9 -0)")
    );
    assert_eq!(texts(&wrote).last(), Some(&"… +3 lines"));
}

#[test]
fn a_patch_names_its_files_and_shows_the_lines_it_changes() {
    let patch = "*** Begin Patch\n*** Update File: src/a.rs\n@@\n context\n-old\n+new\n+more\n*** End Patch";
    let patched = one(answered(json!({"patch": patch}), "", false));
    assert_eq!(patched.subject, "src/a.rs (+2 -1)");
    assert_eq!(texts(&patched), ["old", "new", "more"]);
}

#[test]
fn a_plan_shows_how_far_each_step_is_in_either_tools_words() {
    let tones = |input: Value| -> Vec<DetailTone> {
        (one(call(input)).details.iter())
            .map(|detail| detail.tone)
            .collect()
    };
    let steps = [StepState::Done, StepState::Current, StepState::Pending]
        .map(DetailTone::Step)
        .to_vec();
    let todos = json!({"todos": [
        {"content": "a", "status": "completed"},
        {"content": "b", "status": "in_progress"},
        {"content": "c", "status": "pending"}]});
    let plan = json!({"plan": [
        {"step": "a", "status": "completed"},
        {"step": "b", "status": "in_progress"},
        {"step": "c", "status": "pending"}]});
    assert_eq!(tones(todos), steps);
    assert_eq!(tones(plan), steps);
}

#[test]
fn a_command_given_as_arguments_shows_the_line_its_shell_runs() {
    let subject = |input: Value| one(call(input)).subject;
    assert_eq!(
        subject(json!({"command": ["bash", "-lc", "cargo test"]})),
        "cargo test"
    );
    assert_eq!(subject(json!({"cmd": ["git", "status"]})), "git status");
}

#[test]
fn a_call_no_shape_fits_shows_its_tools_name_with_its_first_text() {
    let other = one(answered(json!({"skill": "shoal\nmore"}), "loaded", false));
    assert_eq!(
        (other.verb.as_str(), other.subject.as_str()),
        ("Tool", "shoal")
    );
    assert_eq!(texts(&other), ["loaded"]);
    let fetched = one(call(
        json!({"url": "https://example.com", "prompt": "summarise"}),
    ));
    assert_eq!(
        (fetched.verb.as_str(), fetched.subject.as_str()),
        ("Fetching", "https://example.com")
    );
    let agent = one(call(json!({"description": "Find callers", "prompt": "…"})));
    assert_eq!(
        (agent.verb.as_str(), agent.subject.as_str()),
        ("Running agent", "Find callers")
    );
}
