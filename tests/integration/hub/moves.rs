use std::fs;

use serde_json::{Value, json};
use shoal_protocol::hub::directory::Keeps;

use super::directory::{
    give_origin, hub_machine, join, listed, machine, wait_for_keeper, workspace,
};
use super::routing::{message_with, scope_of};
use super::shutdowns::{hosting, running, runs_agent};
use super::support::{
    fixture::{Base, home},
    git, git_with_identity, install_hook_script, install_test_script, printed,
    prompt::{AnswerOptions, answer},
    shoal_binary,
    wait::{try_wait_for, wait_for},
};

const PICKER: &str = "#!/bin/sh\ncat > \"$SHOAL_TEST_PICK_INPUT\"\nawk -F '\\t' -v ids=\" $SHOAL_TEST_PICK_ID \" 'index(ids, \" \" $1 \" \") { print }' \"$SHOAL_TEST_PICK_INPUT\"\n";

fn machines(desk_config: &str) -> (Base, Base, Base, String, String) {
    let hub = machine(true, "app");
    let laptop = machine(false, "app");
    let desk = Base::start(home(), desk_config, "desk-app", &[]);
    let laptop_id = join(&laptop, &hub, "laptop");
    let desk_id = join(&desk, &hub, "desk");
    (hub, laptop, desk, laptop_id, desk_id)
}

fn own_spaces(machine: &Base) -> Vec<Value> {
    let listed = machine.ok(&["list"]);
    (listed.as_array().unwrap().iter())
        .filter(|space| space["machine"].is_null())
        .cloned()
        .collect()
}

#[test]
fn a_move_from_a_third_machine_takes_a_workspace_to_a_joined_one_with_its_id_and_number() {
    let (hub, laptop, desk, laptop_id, desk_id) = machines("");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");
    let status = laptop.space(&work);
    let tree = format!("w{}", status["worktree_number"]);
    laptop.ok(&["set", &tree, "--add-label", "benchmark"]);
    let path = status["path"].as_str().unwrap();
    fs::write(format!("{path}/notes"), "only the laptop has this\n").unwrap();
    let path = std::path::Path::new(path);
    git(path, &["add", "notes"]);
    git_with_identity(path, &["commit", "-q", "-m", "notes"]);
    let number = listed(&hub, &work, &laptop_id)["number"].clone();

    let moved = hub.ok(&["move", &work, "--machine", "desk"]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    assert_eq!(listed(&hub, &work, &desk_id)["number"], number);
    let there = desk.space(&work);
    let tree = format!("w{}/labels", there["worktree_number"]);
    let labels = desk.ok(&["view", &tree]);
    assert_eq!(
        labels["entities"][0]["labels"]["benchmark"],
        json!(["record"]),
        "{labels}"
    );
    let there = there["path"].as_str().unwrap();
    let notes = fs::read_to_string(format!("{there}/notes"));
    assert!(
        notes.as_ref().is_ok_and(|notes| notes.contains("laptop")),
        "{notes:?}"
    );
    assert!(own_spaces(&laptop).iter().all(|space| space["id"] != work));
    let told = message_with(&desk, &work, "moved here from machine laptop");
    assert_eq!(told["kind"], "space_moved", "{told}");
}

#[test]
fn a_bare_machine_moves_another_machine_s_workspace_here_with_its_number_and_work() {
    let (hub, laptop, desk, laptop_id, desk_id) = machines("");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");
    let path = laptop.space(&work)["path"].as_str().unwrap().to_owned();
    fs::write(format!("{path}/notes"), "only the laptop has this\n").unwrap();
    let path = std::path::Path::new(&path);
    git(path, &["add", "notes"]);
    git_with_identity(path, &["commit", "-q", "-m", "notes"]);
    let number = listed(&hub, &work, &laptop_id)["number"].clone();
    listed(&desk, &work, &laptop_id);

    let moved = desk.ok(&["move", &work, "--machine"]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    assert_eq!(listed(&hub, &work, &desk_id)["number"], number);
    let here = desk.space(&work);
    let here = here["path"].as_str().unwrap();
    let notes = fs::read_to_string(format!("{here}/notes"));
    assert!(
        notes.as_ref().is_ok_and(|notes| notes.contains("laptop")),
        "{notes:?}"
    );
    assert!(own_spaces(&laptop).iter().all(|space| space["id"] != work));
}

#[test]
fn a_move_to_an_offline_machine_fails_at_once_naming_it() {
    let (_hub, laptop, mut desk, _laptop_id, _desk_id) = machines("");
    let work = workspace(&laptop, "work");
    desk.daemon.kill();

    let refused = laptop.run(&["move", &work, "--machine", "desk", "--json"]);

    assert!(!refused.status.success(), "{}", printed(&refused));
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(error.contains("machine desk is offline"), "{error}");
    assert!(own_spaces(&laptop).iter().any(|space| space["id"] == work));
}

#[test]
fn a_space_the_destination_cannot_take_stays_on_its_machine() {
    let (_hub, laptop, desk, _laptop_id, _desk_id) = machines("");
    let work = workspace(&laptop, "work");

    let moved = laptop.run(&["move", &work, "--machine", "desk", "--json"]);

    assert!(!moved.status.success(), "{}", printed(&moved));
    let report: Value = serde_json::from_slice(&moved.stdout).unwrap();
    assert_eq!(report["failed"][0]["id"], work.as_str(), "{report}");
    assert!(own_spaces(&laptop).iter().any(|space| space["id"] == work));
    assert!(own_spaces(&desk).is_empty());
}

#[test]
fn a_move_whose_import_fails_after_the_claim_ends_the_space_where_it_was() {
    let (hub, laptop, desk, _laptop_id, desk_id) = machines("[hooks]\npost_setup = \"exit 1\"\n");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");

    let moved = laptop.run(&["move", &work, "--machine", "desk", "--json"]);

    assert!(moved.status.success(), "{}", printed(&moved));
    let warning = String::from_utf8_lossy(&moved.stderr);
    assert!(
        warning.contains("the hub says machine desk took"),
        "{warning}"
    );
    listed(&hub, &work, &desk_id);
    assert!(own_spaces(&desk).iter().any(|space| space["id"] == work));
    assert!(own_spaces(&laptop).iter().all(|space| space["id"] != work));
}

#[test]
fn a_space_left_behind_keeps_the_moved_space_as_its_parent() {
    let (hub, laptop, _desk, laptop_id, desk_id) = machines("");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");
    let repo = laptop.repo.to_str().unwrap().to_owned();
    laptop.started(&[&repo, "--branch", "child", "--parent", &work]);
    let child = laptop.id("child");

    let moved = laptop.ok(&["move", &work, "--machine", "desk"]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    listed(&hub, &work, &desk_id);
    wait_for("the child below the moved space", || {
        let child = listed(&hub, &child, &laptop_id);
        (child["parent"] == work.as_str()).then_some(())
    });
}

#[test]
fn a_space_moved_without_its_parent_stays_below_it() {
    let (hub, laptop, desk, _laptop_id, desk_id) = machines("");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");
    let repo = laptop.repo.to_str().unwrap().to_owned();
    laptop.started(&[&repo, "--branch", "child", "--parent", &work]);
    let child = laptop.id("child");

    let moved = laptop.ok(&["move", &child, "--machine", "desk"]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    let arrived = &moved["moved"][0]["arrived"]["space"];
    assert_eq!(arrived["parent"]["id"], work.as_str(), "{moved}");
    // The hub's listing settles after the move returns; a lost parent still
    // fails the wait.
    let mut last = Value::Null;
    let below = try_wait_for(|| {
        last = listed(&hub, &child, &desk_id);
        (last["parent"] == work.as_str()).then_some(())
    });
    if below.is_none() {
        let status = desk.ok(&["list", "--hidden"]);
        panic!(
            "the hub never listed the moved space below its parent: {last}\non the desk: {status}"
        );
    }
    let overview = desk.overview(&child);
    let parent = &overview["fields"]["parent"]["id"];
    assert_eq!(parent, work.as_str(), "{overview}");
    let below = format!("s{}/s", laptop.space(&work)["number"]);
    let children = laptop.ok(&["status", &below]);
    let selector = format!("s{}", desk.space(&child)["number"]);
    let lines = children["lines"].as_array().cloned().unwrap_or_default();
    assert!(
        lines
            .iter()
            .any(|line| line["selector"] == selector.as_str()),
        "{children}"
    );
}

#[test]
fn a_move_on_a_terminal_offers_a_joined_machine_first_then_picks_it() {
    let (hub, laptop, _desk, _laptop_id, desk_id) = machines("");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");
    install_test_script(laptop.root.path().join("bin/fzf"), PICKER);
    let rows = laptop.root.path().join("picker-rows");
    let mut command = laptop.command();
    let picked = format!("0 {desk_id}");
    command
        .env("SHOAL_TEST_PICK_INPUT", &rows)
        .env("SHOAL_TEST_PICK_ID", &picked)
        .args(["move", &work, "--yes"]);
    let terminal = AnswerOptions {
        controlling_terminal: true,
        kill_on_timeout: true,
        terminal_stdout: false,
    };

    let (moved, _) = answer(&mut command, "", terminal);

    assert!(moved.status.success(), "{}", printed(&moved));
    listed(&hub, &work, &desk_id);
    let machines = fs::read_to_string(&rows).unwrap();
    let names: Vec<&str> = (machines.lines())
        .filter_map(|row| row.split_once('\t')?.1.split_once(' '))
        .map(|(_, name)| name)
        .collect();
    assert!(names.contains(&"desk"), "{machines}");
    assert!(!names.contains(&"laptop"), "{machines}");
}

#[test]
fn a_space_s_agent_moves_the_spaces_below_it_with_no_permission() {
    let (hub, laptop, _desk, _laptop_id, desk_id) = machines("");
    give_origin(&laptop);
    let coordinator = workspace(&laptop, "coordinator");
    let repo = laptop.repo.to_str().unwrap().to_owned();
    laptop.started(&[&repo, "--branch", "child", "--parent", &coordinator]);
    let child = laptop.id("child");
    let outside = workspace(&laptop, "outside");
    let scoped = |space: &str| {
        let mut command = laptop.command();
        command.env("SHOAL_SCOPE_TOKEN", scope_of(&laptop, &coordinator));
        laptop.output(command.args(["move", space, "--machine", "desk", "--json"]))
    };

    let moved = scoped(&child);
    let refused = scoped(&outside);

    assert!(moved.status.success(), "{}", printed(&moved));
    listed(&hub, &child, &desk_id);
    assert!(!refused.status.success(), "{}", printed(&refused));
    assert!(
        own_spaces(&laptop)
            .iter()
            .any(|space| space["id"] == outside)
    );
}

#[test]
fn a_space_s_agent_moves_a_child_it_left_behind_to_its_new_machine() {
    let (hub, laptop, desk, laptop_id, desk_id) = machines("");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");
    let repo = laptop.repo.to_str().unwrap().to_owned();
    laptop.started(&[&repo, "--branch", "child", "--parent", &work]);
    let child = laptop.id("child");
    let moved = laptop.ok(&["move", &work, "--machine", "desk"]);
    assert_eq!(moved["failed"], json!([]), "{moved}");
    listed(&hub, &work, &desk_id);
    wait_for("the child below its moved parent", || {
        let child = listed(&desk, &child, &laptop_id);
        (child["parent"] == work.as_str()).then_some(())
    });
    let mut command = desk.command();
    command.env("SHOAL_SCOPE_TOKEN", scope_of(&desk, &work));

    let moved = desk.output(command.args(["move", &child, "--machine", "desk", "--json"]));

    assert!(moved.status.success(), "{}", printed(&moved));
    listed(&hub, &child, &desk_id);
    let overview = desk.overview(&child);
    let parent = &overview["fields"]["parent"]["id"];
    assert_eq!(parent, work.as_str(), "{overview}");
}

#[test]
fn a_space_s_own_move_waits_for_its_agent_s_turn_then_goes() {
    let (hub, laptop, _desk, _laptop_id, desk_id) = machines("");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");
    let mut command = laptop.command();
    command.env("SHOAL_SCOPE_TOKEN", scope_of(&laptop, &work));
    let output = laptop.output(command.args(["move", &work, "--machine", "desk", "--json"]));

    assert!(output.status.success(), "{}", printed(&output));
    let deferred: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(deferred["space"], work.as_str(), "{deferred}");
    listed(&hub, &work, &desk_id);
}

#[test]
fn a_copy_s_agent_is_not_told_that_its_space_moved() {
    let (_hub, laptop, desk, _laptop_id, _desk_id) = machines("");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");

    let copied = laptop.ok(&["move", &work, "--machine", "desk", "--keep"]);

    assert_eq!(copied["failed"], json!([]), "{copied}");
    let copy = copied["moved"][0]["arrived"]["space"]["id"]
        .as_str()
        .unwrap();
    let to = json!({"space": {"space": copy}});
    let alerts = desk.request(json!({"list_alerts": {"to": to, "unread_only": true, "limit": 50}}));
    let told =
        (alerts["data"].as_array().unwrap().iter()).any(|alert| alert["kind"] == "space_moved");
    assert!(!told, "{alerts}");
    assert!(own_spaces(&laptop).iter().any(|space| space["id"] == work));
}

fn laptop_work(hub: &Base, laptop: &Base, laptop_id: &str) -> String {
    give_origin(laptop);
    let work = workspace(laptop, "work");
    let path = laptop.space(&work)["path"].as_str().unwrap().to_owned();
    fs::write(format!("{path}/notes"), "only the laptop has this\n").unwrap();
    listed(hub, &work, laptop_id);
    work
}

fn restores(machine: &Base, file: &std::path::Path, work: &str) {
    let file = file.to_str().unwrap();
    let restored = machine.ok(&["restore", "--from", file, "--no-resume"]);
    assert_eq!(restored["space"]["id"], work, "{restored}");
}

#[test]
fn a_move_to_a_file_of_another_machine_s_space_writes_it_where_the_command_runs() {
    let (hub, laptop, desk, laptop_id, _) = machines("");
    let work = laptop_work(&hub, &laptop, &laptop_id);
    let file = hub.root.path().join("work.shoal");

    let moved = hub.ok(&["move", &work, "-o", file.to_str().unwrap()]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    assert!(own_spaces(&laptop).iter().all(|space| space["id"] != work));
    restores(&desk, &file, &work);
}

#[test]
fn a_move_to_standard_output_of_another_machine_s_space_writes_it_there() {
    let (hub, laptop, desk, laptop_id, _) = machines("");
    let work = laptop_work(&hub, &laptop, &laptop_id);

    let moved = hub.output(hub.command().args(["move", &work, "-o", "-"]));

    assert!(moved.status.success(), "{}", printed(&moved));
    assert!(own_spaces(&laptop).iter().all(|space| space["id"] != work));
    let file = desk.root.path().join("work.shoal");
    fs::write(&file, &moved.stdout).unwrap();
    restores(&desk, &file, &work);
}

#[test]
fn a_file_the_command_cannot_create_refuses_another_machine_s_move_before_it_starts() {
    let (hub, laptop, _, laptop_id, _) = machines("");
    let work = laptop_work(&hub, &laptop, &laptop_id);
    let missing = hub.root.path().join("missing/work.shoal");

    let refused = hub.run(&["move", &work, "-o", missing.to_str().unwrap()]);

    assert!(!refused.status.success(), "{}", printed(&refused));
    let file = hub.root.path().join("work.shoal");
    let moved = hub.ok(&["move", &work, "-o", file.to_str().unwrap()]);
    assert_eq!(moved["failed"], json!([]), "{moved}");
}

#[test]
fn a_copy_of_another_machine_s_space_goes_to_a_file_and_leaves_no_package_there() {
    let (hub, laptop, desk, laptop_id, _) = machines("");
    let work = laptop_work(&hub, &laptop, &laptop_id);
    let file = hub.root.path().join("copy.shoal");

    let copied = hub.ok(&["move", &work, "--keep", "-o", file.to_str().unwrap()]);

    assert_eq!(copied["failed"], json!([]), "{copied}");
    assert!(own_spaces(&laptop).iter().any(|space| space["id"] == work));
    let copies = laptop.root.path().join("state/moves/copies");
    let left = fs::read_dir(&copies).map_or(0, Iterator::count);
    assert_eq!(left, 0, "{}", copies.display());
    let restored = desk.ok(&["restore", "--from", file.to_str().unwrap(), "--no-resume"]);
    assert_ne!(restored["space"]["id"], work, "{restored}");
}

fn laptop_removed_work(hub: &Base, laptop: &Base, laptop_id: &str) -> String {
    give_origin(laptop);
    let work = workspace(laptop, "work");
    listed(hub, &work, laptop_id);
    laptop.ok(&["rm", &work, "--wait", "--yes"]);
    wait_for_keeper(hub, &work, Keeps::Record);
    work
}

#[test]
fn another_machine_s_removed_record_goes_to_a_file_and_stays_there_without_a_package() {
    let (hub, laptop, desk, laptop_id, _) = machines("");
    let work = laptop_removed_work(&hub, &laptop, &laptop_id);
    let file = hub.root.path().join("record.shoal");

    let moved = hub.ok(&["move", &work, "-o", file.to_str().unwrap()]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    assert!(keeps_removed(&laptop, &work));
    let copies = laptop.root.path().join("state/moves/copies");
    let left = fs::read_dir(&copies).map_or(0, Iterator::count);
    assert_eq!(left, 0, "{}", copies.display());
    restores(&desk, &file, &work);
}

#[test]
fn another_machine_s_removed_record_goes_to_a_directory_with_a_live_space() {
    let (hub, laptop, desk, laptop_id, _) = machines("");
    let work = laptop_removed_work(&hub, &laptop, &laptop_id);
    give_origin(&hub);
    let here = workspace(&hub, "here");
    let directory = hub.root.path().join("moved");

    let moved = hub.ok(&["move", &work, &here, "-o", directory.to_str().unwrap()]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    assert!(keeps_removed(&laptop, &work));
    restores(&desk, &directory.join(format!("{work}.shoal")), &work);
    restores(&desk, &directory.join(format!("{here}.shoal")), &here);
}

#[test]
fn another_machine_s_removed_record_moves_from_there_to_a_joined_machine() {
    let (hub, laptop, desk, laptop_id, _) = machines("");
    let work = laptop_removed_work(&hub, &laptop, &laptop_id);

    let moved = hub.ok(&["move", &work, "--machine", "desk"]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    assert!(!keeps_removed(&laptop, &work));
    assert!(keeps_removed(&desk, &work));
}

fn packages_in(directory: &std::path::Path) -> Vec<String> {
    let entries = fs::read_dir(directory).into_iter().flatten().flatten();
    let names = entries.map(|entry| entry.file_name().to_string_lossy().into_owned());
    names.filter(|name| name.ends_with(".shoal")).collect()
}

#[test]
fn spaces_of_two_machines_go_to_a_directory_a_file_each() {
    let (hub, laptop, desk, laptop_id, _) = machines("");
    let work = laptop_work(&hub, &laptop, &laptop_id);
    give_origin(&hub);
    let here = workspace(&hub, "here");
    let directory = hub.root.path().join("moved");

    let moved = hub.ok(&["move", &work, &here, "-o", directory.to_str().unwrap()]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    assert!(own_spaces(&laptop).iter().all(|space| space["id"] != work));
    assert!(own_spaces(&hub).iter().all(|space| space["id"] != here));
    restores(&desk, &directory.join(format!("{work}.shoal")), &work);
    restores(&desk, &directory.join(format!("{here}.shoal")), &here);
}

#[test]
fn several_spaces_of_another_machine_go_to_a_directory_a_file_each() {
    let (hub, laptop, _desk, laptop_id, _) = machines("");
    let work = laptop_work(&hub, &laptop, &laptop_id);
    let other = workspace(&laptop, "other");
    listed(&hub, &other, &laptop_id);
    let directory = hub.root.path().join("moved");

    let moved = hub.ok(&["move", &work, &other, "-o", directory.to_str().unwrap()]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    let mut written = packages_in(&directory);
    written.sort();
    let mut expected = vec![format!("{work}.shoal"), format!("{other}.shoal")];
    expected.sort();
    assert_eq!(written, expected);
    let left = own_spaces(&laptop);
    assert!(
        left.iter()
            .all(|space| space["id"] != work && space["id"] != other)
    );
}

#[test]
fn a_move_of_two_machines_spaces_asks_what_the_other_ends_before_either_ends() {
    let (hub, laptop, _desk, laptop_id, _) = machines("");
    let work = laptop_work(&hub, &laptop, &laptop_id);
    let repo = laptop.repo.to_str().unwrap().to_owned();
    laptop.started(&[&repo, "--branch", "below", "--parent", &work]);
    let here = workspace(&hub, "here");
    let directory = hub.root.path().join("moved");
    let to = directory.to_str().unwrap();

    let refused = hub.run(&["move", &work, &here, "-o", to]);

    assert!(!refused.status.success(), "{}", printed(&refused));
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("below"), "{}", printed(&refused));
    assert!(own_spaces(&laptop).iter().any(|space| space["id"] == work));
    assert!(own_spaces(&hub).iter().any(|space| space["id"] == here));
    assert_eq!(packages_in(&directory), Vec::<String>::new());
    let moved = hub.ok(&["move", &work, &here, "-o", to, "--yes"]);
    assert_eq!(moved["failed"], json!([]), "{moved}");
    assert_eq!(packages_in(&directory).len(), 2, "{moved}");
}

#[test]
fn a_space_another_machine_refuses_ends_none_here_even_with_yes() {
    let (hub, laptop, _desk, laptop_id, _) = machines("");
    let repo = laptop.repo.to_str().unwrap().to_owned();
    laptop.started(&[&repo, "--branch", "scratch", "--disposable"]);
    let scratch = laptop.id("scratch");
    listed(&hub, &scratch, &laptop_id);
    let here = workspace(&hub, "here");
    let directory = hub.root.path().join("moved");
    let to = directory.to_str().unwrap();

    let refused = hub.run(&["move", &scratch, &here, "-o", to, "--yes"]);

    assert!(!refused.status.success(), "{}", printed(&refused));
    assert!(own_spaces(&hub).iter().any(|space| space["id"] == here));
    assert!(
        own_spaces(&laptop)
            .iter()
            .any(|space| space["id"] == scratch)
    );
    assert_eq!(packages_in(&directory), Vec::<String>::new());
}

fn keeps_removed(machine: &Base, id: &str) -> bool {
    let removed = machine.ok(&["restore"])["removed"].clone();
    (removed.as_array().unwrap().iter()).any(|record| record["workspace_id"] == id)
}

#[test]
fn a_removed_space_s_record_moves_to_a_joined_machine_where_its_restore_opens_it() {
    let (hub, laptop, desk, laptop_id, _) = machines("");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");
    listed(&hub, &work, &laptop_id);
    laptop.ok(&["rm", &work, "--wait", "--yes"]);

    let moved = laptop.ok(&["move", &work, "--machine", "desk"]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    assert!(!keeps_removed(&laptop, &work));
    assert!(keeps_removed(&desk, &work));
    desk.ok(&["restore", &work, "--no-resume"]);
    assert!(own_spaces(&desk).iter().any(|space| space["id"] == work));
}

#[test]
fn a_removed_space_s_record_the_destination_cannot_take_stays_on_its_machine() {
    let (_hub, laptop, desk, _laptop_id, _desk_id) = machines("");
    let work = workspace(&laptop, "work");
    laptop.ok(&["rm", &work, "--wait", "--yes"]);

    let moved = laptop.run(&["move", &work, "--machine", "desk", "--json"]);

    assert!(!moved.status.success(), "{}", printed(&moved));
    assert!(keeps_removed(&laptop, &work));
    assert!(!keeps_removed(&desk, &work));
}

fn queueing_machines() -> (Base, Base) {
    let agent = "\
        [agents.profiles.pi]\ncommand = ['sh', '-c', 'exec sleep 600']\n";
    let hub = format!(
        "machine.max_heavy_agents = 4\n{agent}[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n"
    );
    let hub = hosting(Base::start(home(), &hub, "app", &[]));
    let laptop = format!("machine.max_heavy_agents = 1\n{agent}");
    let laptop = hosting(Base::start(home(), &laptop, "app", &[]));
    give_origin(&laptop);
    join(&laptop, &hub, "laptop");
    (hub, laptop)
}

fn queued_here(machine: &Base, id: &str) -> Option<Value> {
    let queue = machine.ok(&["queue"]);
    (queue["entries"].as_array().unwrap().iter())
        .filter(|listed| listed["here"] == true)
        .map(|listed| listed["entry"].clone())
        .find(|entry| entry["space_id"] == id)
}

#[test]
fn a_moved_space_whose_agent_waits_in_the_queue_starts_it_where_it_arrives() {
    let (hub, laptop) = queueing_machines();
    let repo = laptop.repo.to_str().unwrap().to_owned();
    running(&laptop, &["start", &repo, "--branch", "busy"], "busy");
    let args = [
        "start",
        &repo,
        "--branch",
        "queued",
        "--machine",
        "laptop",
        "--agent",
        "pi",
        "--name",
        "queued",
        "--json",
        "--",
        "Fix the login",
    ];
    let started = laptop.run(&args);
    assert!(started.status.success(), "{}", printed(&started));
    let queued = laptop.id("queued");
    wait_for("the launch waiting for a slot", || {
        let entry = queued_here(&laptop, &queued)?;
        (entry["state"] == "queued" && entry["blockers"].is_null()).then_some(())
    });

    let moved = laptop.ok(&["move", &queued, "--machine", &hub_machine(&hub)]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    wait_for("the moved space's agent running on the hub", || {
        runs_agent(&hub, &queued).then_some(())
    });
    assert_eq!(queued_here(&laptop, &queued), None);
    assert!(
        own_spaces(&laptop)
            .iter()
            .all(|space| space["id"] != queued)
    );
}

pub(super) const RESUMING_CLAUDE: &str = "[agents.profiles.claude]\ncommand = ['sh', '-c', 'exec sh \"$HOME/agent.sh\" \"$@\"', 'claude']\n";

/// Records the arguments of a restore, and otherwise reports a session
/// whose transcript a move carries, does the shell command `work` and waits
/// between turns.
pub(super) fn resuming_agent(work: &str) -> String {
    format!(
        "if [ \"$1\" = --resume ]; then printf '%s\\0' \"$@\" > \"$HOME/resumed.tmp\"; mv \"$HOME/resumed.tmp\" \"$HOME/resumed\"; exec sleep 600; fi\n\
         mkdir -p \"$HOME/.claude/projects/p\"\n\
         printf '{{\"type\":\"user\"}}\\n' > \"$HOME/.claude/projects/p/moved-session.jsonl\"\n\
         printf '{{\"session_id\":\"moved-session\"}}' | '{shoal}' internal agent-state idle >/dev/null || exit 3\n\
         {work}\n\
         touch \"$HOME/reported\"\n\
         exec sleep 600\n",
        shoal = shoal_binary()
    )
}

#[test]
fn a_moved_space_s_restored_agent_opens_with_where_its_space_moved() {
    let root = home();
    // The child's setup holds the import open until the parent's restore,
    // which the import queued before it, has resolved its command.
    let hook = root.path().join("post-setup.sh");
    let held_child = format!(
        "[ \"$(git branch --show-current)\" = child ] || exit 0\n\
         i=0\n\
         while [ ! -e '{}' ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i + 1)); done\n",
        root.path().join("resumed").display()
    );
    install_hook_script(&hook, &held_child);
    let hub = format!(
        "{RESUMING_CLAUDE}[hooks]\npost_setup = '{}'\n[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n",
        hook.display()
    );
    // The hub puts the carried transcript where its Claude Code looks.
    let hub = (&*hub, &[("SHOAL_DEV_USER_FILES", "1")][..]);
    let hub = hosting(Base::start_with_env(root, hub, "app", &[]));
    let laptop = hosting(Base::start(home(), RESUMING_CLAUDE, "app", &[]));
    give_origin(&laptop);
    join(&laptop, &hub, "laptop");
    for machine in [&hub, &laptop] {
        fs::write(machine.root.path().join("agent.sh"), resuming_agent(":")).unwrap();
    }
    let work = workspace(&laptop, "work");
    let repo = laptop.repo.to_str().unwrap();
    laptop.started(&[repo, "--branch", "child", "--parent", &work]);
    let started = laptop.run(&["start", "--in", &work, "--agent", "claude", "--json"]);
    assert!(started.status.success(), "{}", printed(&started));
    let reported = laptop.root.path().join("reported");
    wait_for("the agent's session", || reported.exists().then_some(()));

    let hub_id = hub_machine(&hub);
    let moved = laptop.ok(&["move", &work, "--machine", &hub_id, "--recursive", "--yes"]);

    assert_eq!(moved["failed"], json!([]), "{moved}");
    let resumed = hub.root.path().join("resumed");
    let resumed = wait_for("the restored agent", || fs::read_to_string(&resumed).ok());
    assert!(
        resumed.starts_with("--resume\0moved-session\0"),
        "{resumed}"
    );
    assert!(
        resumed.contains("moved here from machine laptop"),
        "{resumed}"
    );
}

#[test]
fn a_handed_over_space_s_restored_agent_opens_with_where_its_space_moved() {
    // The hub checks the disk threshold for packages even with warnings off.
    let hub = format!(
        "machine.overload.warning.disk_free_gib = 1\n{RESUMING_CLAUDE}[machine.hub]\nenabled = true\nlisten = \"127.0.0.1:0\"\n"
    );
    // The hub puts the carried transcript where its Claude Code looks.
    let hub = (&*hub, &[("SHOAL_DEV_USER_FILES", "1")][..]);
    let hub = hosting(Base::start_with_env(home(), hub, "app", &[]));
    let laptop = hosting(Base::start(home(), RESUMING_CLAUDE, "app", &[]));
    give_origin(&laptop);
    join(&laptop, &hub, "laptop");
    // A hand-over takes only spaces with something to do, and a restore opens
    // with the waiting alerts only between turns, so the agent leaves a run.
    let building = format!(
        "'{}' run -- sh -c 'touch \"$HOME/building\"; i=0; while [ ! -e \"$HOME/resumed\" ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i + 1)); done' < /dev/null > /dev/null 2>&1 &",
        shoal_binary()
    );
    for machine in [&hub, &laptop] {
        let agent = resuming_agent(&building);
        fs::write(machine.root.path().join("agent.sh"), agent).unwrap();
    }
    let work = workspace(&laptop, "work");
    let started = laptop.run(&["start", "--in", &work, "--agent", "claude", "--json"]);
    assert!(started.status.success(), "{}", printed(&started));
    let reported = laptop.root.path().join("reported");
    wait_for("the agent's session", || reported.exists().then_some(()));
    let building = laptop.root.path().join("building");
    wait_for("the agent's run", || building.exists().then_some(()));

    laptop.ok(&["pause"]);

    let resumed = hub.root.path().join("resumed");
    let resumed = wait_for("the restored agent", || fs::read_to_string(&resumed).ok());
    assert!(
        resumed.starts_with("--resume\0moved-session\0"),
        "{resumed}"
    );
    for said in [
        "moved here from machine laptop",
        "Machine laptop built the package this space continues from",
    ] {
        assert!(resumed.contains(said), "{resumed}");
    }
}

#[test]
fn an_archive_source_keeps_waiting_when_the_importer_removes_unfinished_work() {
    let (hub, laptop, desk, laptop_id, desk_id) = machines("");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");
    listed(&hub, &work, &laptop_id);
    laptop.ok(&["done", &work]);
    laptop.ok(&["rm", &work, "--wait", "--yes"]);
    wait_for_keeper(&hub, &work, Keeps::Completion);
    let archive = laptop.root.path().join("work.shoal");
    laptop.ok(&["move", &work, "-o", archive.to_str().unwrap()]);
    restores(&desk, &archive, &work);
    assert!(keeps_removed(&laptop, &work));
    listed(&laptop, &work, &desk_id);
    check_unfinished_removal(&laptop, &desk, &work);

    git(&laptop.repo, &["branch", "-f", "work", "HEAD"]);
    git(&laptop.repo, &["branch", "-D", "work"]);
    workspace(&laptop, "work");
    let failed = laptop.run(&["restore", &work, "--no-resume"]);
    assert!(!failed.status.success(), "{}", printed(&failed));
    assert!(keeps_removed(&laptop, &work));
    let db = laptop.database();
    let completed = shoal_store::test_support::kept_records(&db, "completed_removals").unwrap();
    assert!(
        !completed.iter().any(|(id, _)| id == &work),
        "{completed:?}"
    );
}

#[test]
fn restoring_the_archive_source_invalidates_the_importers_completion() {
    let (hub, laptop, desk, laptop_id, desk_id) = machines("");
    give_origin(&laptop);
    let work = workspace(&laptop, "work");
    listed(&hub, &work, &laptop_id);
    laptop.ok(&["rm", &work, "--wait", "--yes"]);
    wait_for_keeper(&hub, &work, Keeps::Record);
    let archive = laptop.root.path().join("work.shoal");
    laptop.ok(&["move", &work, "-o", archive.to_str().unwrap()]);
    restores(&desk, &archive, &work);
    assert!(keeps_removed(&laptop, &work));
    listed(&laptop, &work, &desk_id);
    desk.ok(&["done", &work]);
    desk.ok(&["rm", &work, "--wait", "--yes"]);
    wait_for_keeper(&hub, &work, Keeps::Completion);
    laptop.ok(&["restore", &work, "--no-resume"]);
    listed(&hub, &work, &laptop_id);
    check_unfinished_removal(&hub, &laptop, &work);
}

fn check_unfinished_removal(observer: &Base, owner: &Base, work: &str) {
    let dependent = workspace(observer, "dependent");
    observer.ok(&[
        "set",
        &dependent,
        "--add-blocker",
        work,
        "--reason",
        "Wait for work",
    ]);
    owner.ok(&["rm", work, "--wait", "--yes"]);
    let number = observer.space(&dependent)["number"].clone();
    let command = format!("shoal set s{number} --remove-blocker {work}");
    wait_for("the observer to show the unfinished removal", || {
        let progress = observer.ok(&["progress", "--space", &dependent]);
        let blocker = &progress["blockers"][0];
        blocker["name"].as_str()?.contains(&command).then_some(())
    });
}

#[test]
fn a_remote_restore_places_session_files_and_trusts_the_worktree_only_on_the_keeper() {
    let mut hub = machine(true, "app");
    give_origin(&hub);
    let work = workspace(&hub, "work");
    hub.save_last_session(
        &work,
        r#"{"execution":"earlier","agent":"claude","mode":"worker","session":"work-session"}"#,
    );
    let transcript = ".claude/projects/-work/work-session.jsonl";
    let source = hub.root.path().join(transcript);
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, "{\"turn\":1}\n").unwrap();
    hub.ok(&["rm", &work, "--wait", "--yes"]);

    let env = [("SHOAL_DEV_USER_FILES", "1")];
    let laptop = Base::start_with_env(home(), ("", &env), "other", &[]);
    join(&laptop, &hub, "laptop");
    let moved = hub.ok(&["move", &work, "--machine", "laptop"]);
    assert_eq!(moved["failed"], json!([]), "{moved}");
    wait_for_keeper(&hub, &work, Keeps::Record);
    fs::remove_file(&source).unwrap();
    let keeper = laptop.root.path();
    assert!(!keeper.join(transcript).exists());
    assert!(!keeper.join(".claude.json").exists());

    let restored = hub.ok_from(
        hub.command().env("SHOAL_DEV_USER_FILES", "1"),
        &["restore", &work, "--no-resume"],
    );
    let opened = &restored["reopened"][0];
    assert_eq!(opened["machine"], "laptop", "{restored}");
    assert_eq!(opened["warnings"], json!([]), "{restored}");
    assert_eq!(
        fs::read_to_string(keeper.join(transcript)).unwrap(),
        "{\"turn\":1}\n"
    );
    let config: Value =
        serde_json::from_slice(&fs::read(keeper.join(".claude.json")).unwrap()).unwrap();
    let path = fs::canonicalize(opened["space"]["path"].as_str().unwrap()).unwrap();
    let directory = path.parent().unwrap().to_str().unwrap();
    assert_eq!(
        config["projects"][directory]["hasTrustDialogAccepted"], true,
        "{config}"
    );
    assert!(!source.exists());
    assert!(!hub.root.path().join(".claude.json").exists());
}
