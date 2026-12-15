use serde_json::{Value, json};

use super::{
    numbers::reroute,
    shutdowns::{machines, running, runs_agent},
    support::{daemon_client, fixture::Base, printed, wait::wait_for},
};

fn reported(hub: &Base, id: &str, ready: impl Fn(&Value) -> bool) -> Value {
    let root = hub.root.path();
    let method =
        json!({"select_spaces": {"spaces": [], "machines": [{"named": "laptop"}], "below": false}});
    let request = json!({"protocol": daemon_client::protocol(root), "id": 1, "method": method});
    wait_for("the laptop's report of the space", || {
        let selected = daemon_client::exchange(root, &request);
        let spaces = selected["data"].as_array()?.clone();
        (spaces.into_iter())
            .map(|located| located["elsewhere"]["space"].clone())
            .find(|space| space["id"] == id && ready(space))
    })
}

fn running_on_laptop() -> (Base, Base, String) {
    let (hub, laptop) = machines();
    let repo = laptop.repo.to_str().unwrap().to_owned();
    let work = running(&laptop, &["start", &repo, "--branch", "work"], "work");
    reported(&hub, &work, |space| space["stoppable"] == true);
    (hub, laptop, work)
}

pub(super) fn offline(hub: &Base, laptop: &Base) {
    reroute(laptop, Some("false"));
    wait_for("the hub to see the laptop go", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let laptop = (members.as_array().unwrap().iter()).find(|member| member["name"] == "laptop");
        (laptop?["connected"] == false).then_some(())
    });
}

#[test]
fn stop_and_resume_take_the_spaces_another_machine_reports_by_its_name_or_number() {
    let (hub, laptop, work) = running_on_laptop();

    let stopped = hub.ok(&["stop", "--machine", "laptop"]);
    assert_eq!(stopped["stopped"], true, "{stopped}");
    wait_for("the agent stopped on the laptop", || {
        (!runs_agent(&laptop, &work)).then_some(())
    });
    reported(&hub, &work, |space| space["resumable"] == "saved");

    let members = hub.ok(&["network", "ls"])["members"].clone();
    let listed = (members.as_array().unwrap().iter())
        .find(|member| member["name"] == "laptop")
        .unwrap();
    let number = listed["number"].to_string();
    let resumed = hub.ok(&["resume", "--machine", &number]);
    let [queued] = resumed["elsewhere"].as_array().unwrap().as_slice() else {
        panic!("expected the laptop's space to resume: {resumed}");
    };
    assert_eq!(queued["machine"], "laptop", "{resumed}");
    assert_eq!(queued["queued"][0]["kind"], "restore", "{resumed}");
}

#[test]
fn an_offline_machine_holds_its_stops_at_the_hub_and_refuses_its_resumes() {
    let (hub, laptop, work) = running_on_laptop();
    offline(&hub, &laptop);

    let held = hub.run(&["stop", "--machine", "laptop"]);
    assert!(held.status.success(), "{}", printed(&held));
    let shown = printed(&held).to_string();
    assert!(shown.contains("machine laptop is offline"), "{shown}");

    let refused = hub.run(&["resume", &work]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let shown = printed(&refused).to_string();
    assert!(shown.contains("machine laptop is offline"), "{shown}");
}

#[test]
fn a_resume_by_machine_skips_an_offline_machine_s_spaces() {
    let (hub, laptop, work) = running_on_laptop();
    laptop.ok(&["stop", &work]);
    reported(&hub, &work, |space| space["resumable"] == "saved");
    offline(&hub, &laptop);

    let members = hub.ok(&["network", "ls"])["members"].clone();
    let listed = (members.as_array().unwrap().iter())
        .find(|member| member["name"] == "laptop")
        .unwrap();
    let number = listed["number"].to_string();
    let resumed = hub.ok(&["resume", "--machine", &number]);
    let [skipped] = resumed["skipped"].as_array().unwrap().as_slice() else {
        panic!("expected the laptop's space to be skipped: {resumed}");
    };
    assert_eq!(skipped["machine"], "laptop", "{resumed}");
}

#[test]
fn a_discard_by_machine_discards_the_agents_another_machine_stopped() {
    let (hub, laptop, work) = running_on_laptop();
    laptop.ok(&["stop", &work]);
    reported(&hub, &work, |space| space["resumable"] == "saved");

    let discarded = hub.ok(&["restore", "--discard-agent", "--machine", "laptop"]);
    assert_eq!(
        discarded["discarded"].as_array().map(Vec::len),
        Some(1),
        "{discarded}"
    );
    reported(&hub, &work, |space| space["resumable"].is_null());
}

fn removed_chat(hub: &Base, laptop: &Base, name: &str) -> String {
    let repo = laptop.repo.to_str().unwrap();
    let chat = running(
        laptop,
        &["start", repo, "--mode", "chat", "--machine", "laptop"],
        name,
    );
    laptop.ok(&["rm", &chat, "--wait", "--yes"]);
    super::directory::wait_for_keeper(hub, &chat, shoal_protocol::hub::directory::Keeps::Record);
    chat
}

#[test]
fn a_remote_restore_resumes_a_chat_on_its_machine_unless_asked_to_leave_it_stopped() {
    let (hub, laptop) = machines();
    let saved = removed_chat(&hub, &laptop, "saved");
    let report = hub.ok(&["restore", &saved, "--no-resume"]);
    let opened = &report["reopened"][0];
    assert_eq!(opened["machine"], "laptop", "{report}");
    assert_eq!(opened["agents_saved"], true, "{report}");
    assert!(!runs_agent(&laptop, &saved));
    let resumed = removed_chat(&hub, &laptop, "notes");
    let report = hub.ok(&["restore", &resumed]);
    assert_eq!(report["elsewhere"][0]["machine"], "laptop", "{report}");
    assert_eq!(
        report["elsewhere"][0]["queued"][0]["space_id"], resumed,
        "{report}"
    );
    wait_for("the laptop to resume the chat", || {
        runs_agent(&laptop, &resumed).then_some(())
    });
}

#[test]
fn a_remote_restore_names_the_offline_keeper_and_when_the_hub_last_saw_it() {
    let (hub, laptop) = machines();
    let chat = removed_chat(&hub, &laptop, "notes");
    offline(&hub, &laptop);
    let refused = hub.run(&["restore", &chat]);
    assert!(!refused.status.success(), "{}", printed(&refused));
    let shown = printed(&refused).to_string();
    assert!(
        shown.contains("machine laptop is offline (last seen"),
        "{shown}"
    );
}

#[test]
fn a_focused_remote_restore_attaches_the_callers_terminal_to_the_resumed_chat() {
    use super::support::prompt::{self, AnswerOptions};

    let (hub, laptop) = machines();
    let root = laptop.root.path();
    let chat = removed_chat(&hub, &laptop, "talk");
    std::fs::write(root.join("zmx-keep-sessions"), "").unwrap();
    let options = AnswerOptions {
        controlling_terminal: true,
        kill_on_timeout: true,
        terminal_stdout: true,
    };
    let mut command = hub.command();
    command.args(["restore", &chat, "--focus"]);
    let (output, transcript) = prompt::answer(&mut command, "", options);
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    assert!(
        transcript.contains("as chat") && transcript.contains("on laptop"),
        "{transcript}"
    );
    let calls = std::fs::read_to_string(root.join("zmx-calls")).unwrap();
    assert!(calls.contains(r#"["attach", "#), "{calls}");
}

#[test]
fn a_focused_remote_restore_resumes_a_stopped_agent_and_leaves_an_older_session_saved() {
    let (hub, mut laptop) = machines();
    let work = super::directory::workspace(&laptop, "work");
    laptop.save_last_session(
        &work,
        r#"{"execution":"earlier","agent":"pi","mode":"worker"}"#,
    );
    laptop.save_agent(&work, "stopped", r#"{"agent":"pi","mode":"worker"}"#);
    laptop.ok(&["rm", &work, "--wait", "--yes"]);
    super::directory::wait_for_keeper(&hub, &work, shoal_protocol::hub::directory::Keeps::Record);

    let report = hub.ok(&["restore", &work, "--focus"]);
    let queued = report["elsewhere"][0]["queued"].as_array().unwrap();
    assert_eq!(queued.len(), 1, "{report}");
    assert_eq!(queued[0]["execution"], "stopped", "{report}");
    let saved = laptop.saved(&work);
    assert!(
        saved
            .iter()
            .any(|entry| entry.execution.as_str() == "earlier"),
        "{saved:?}"
    );
}
