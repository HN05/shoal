use std::fs;

use shoal_client::files::{Upload, read, upload};
use shoal_protocol::files::UploadSource;
use shoal_protocol::hub::directory::Keeps;
use shoal_protocol::space_names::SpaceSelector;

use super::{
    directory::{join, listed, machine, wait_for_keeper, workspace},
    following::app,
    numbers::reroute,
    support::{
        fixture::Base,
        install_test_script, printed,
        prompt::{self, AnswerOptions},
        wait::wait_for,
    },
};

fn laptop_with_notes(hub: &Base) -> (Base, String) {
    let laptop = machine(false, "app");
    let laptop_id = join(&laptop, hub, "laptop");
    let space = workspace(&laptop, "notes");
    let notes = laptop.root.path().join("notes.md");
    fs::write(&notes, "plan").unwrap();
    laptop.ok(&["files", "add", notes.to_str().unwrap(), "--space", &space]);
    listed(hub, &space, &laptop_id);
    (laptop, space)
}

fn first_file(machine: &Base, space: &str) -> i64 {
    machine.ok(&["files", space])[0]["id"].as_i64().unwrap()
}

#[test]
fn another_machine_lists_and_reads_a_spaces_files_by_the_machine_that_keeps_them() {
    let hub = machine(true, "app");
    let (_laptop, space) = laptop_with_notes(&hub);
    let listed = hub.ok(&["files", &space]);
    let file = &listed[0];
    assert_eq!(file["machine"], "laptop", "{listed}");
    assert!(file.get("path").is_none(), "{listed}");
    let id = file["id"].as_i64().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let selected = SpaceSelector::id(&space.as_str().into());
    let bytes = runtime.block_on(async {
        let read = read(&app(&hub), selected, id).await.unwrap();
        read.to_end().await.unwrap()
    });
    assert_eq!(bytes, b"plan");
}

fn laptop_that_removed_notes(hub: &Base) -> (Base, String, i64) {
    let (laptop, space) = laptop_with_notes(hub);
    laptop.ok(&["rm", &space, "--wait", "--yes"]);
    wait_for_keeper(hub, &space, Keeps::Files);
    let listed = hub.ok(&["files", &space]);
    assert_eq!(listed[0]["machine"], "laptop", "{listed}");
    let id = listed[0]["id"].as_i64().unwrap();
    (laptop, space, id)
}

#[test]
fn another_machine_lists_and_reads_the_files_a_removed_space_left() {
    let hub = machine(true, "app");
    let (_laptop, space, id) = laptop_that_removed_notes(&hub);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let selected = SpaceSelector::id(&space.as_str().into());
    let bytes = runtime.block_on(async {
        let read = read(&app(&hub), selected, id).await.unwrap();
        read.to_end().await.unwrap()
    });
    assert_eq!(bytes, b"plan");
}

fn read_only_subtrees(hub: &Base) {
    hub.ok(&["config", "set", "permissions.read_any_space", "deny"]);
}

#[test]
fn a_removed_spaces_files_on_another_machine_stay_outside_a_scope_that_misses_it() {
    let hub = machine(true, "app");
    let (_laptop, space, id) = laptop_that_removed_notes(&hub);
    read_only_subtrees(&hub);
    let own = workspace(&hub, "own");
    let issued = hub.request(serde_json::json!({"issue_scope": {"space": own}}));
    let scoped = app(&hub).scope(issued["data"].as_str().unwrap().into());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let refused = runtime.block_on(read(&scoped, SpaceSelector::id(&space.as_str().into()), id));
    let error = format!("{:#}", refused.err().expect("a refusal"));
    assert!(error.contains("scope"), "{error}");
}

#[test]
fn a_space_of_another_machine_reads_no_file_outside_its_scope() {
    let hub = machine(true, "app");
    let (_laptop, space) = laptop_with_notes(&hub);
    let id = first_file(&hub, &space);
    read_only_subtrees(&hub);
    let own = workspace(&hub, "own");
    let issued = hub.request(serde_json::json!({"issue_scope": {"space": own}}));
    let token = issued["data"].as_str().unwrap();
    let scoped = app(&hub).scope(token.into());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let refused = runtime.block_on(read(&scoped, SpaceSelector::id(&space.as_str().into()), id));
    let error = format!("{:#}", refused.err().expect("a refusal"));
    assert!(error.contains("scope"), "{error}");
}

#[test]
fn reading_a_file_on_an_offline_machine_fails_at_once_naming_it() {
    let hub = machine(true, "app");
    let (laptop, space) = laptop_with_notes(&hub);
    let id = first_file(&hub, &space);
    reroute(&laptop, Some("false"));
    wait_for("the hub to see the laptop go", || {
        let members = hub.ok(&["network", "ls"])["members"].clone();
        let laptop = (members.as_array().unwrap().iter()).find(|member| member["name"] == "laptop");
        (laptop?["connected"] == false).then_some(())
    });
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let refused = runtime.block_on(read(
        &app(&hub),
        SpaceSelector::id(&space.as_str().into()),
        id,
    ));
    let error = format!("{:#}", refused.err().expect("a refusal"));
    assert!(error.contains("machine laptop is offline"), "{error}");
}

#[test]
fn listing_paths_fetches_the_files_another_machine_keeps() {
    let hub = machine(true, "app");
    let (_laptop, space) = laptop_with_notes(&hub);
    let output = hub.run(&["files", &space, "--path"]);
    let shown = printed(&output).to_string();
    assert!(output.status.success(), "{shown}");
    let path = String::from_utf8(output.stdout).unwrap();
    assert!(path.contains("/.fetched/"), "{shown}");
    assert_eq!(fs::read_to_string(path.trim_end()).unwrap(), "plan");
}

#[test]
fn listing_paths_fails_naming_a_file_it_cannot_fetch() {
    let hub = machine(true, "app");
    let (laptop, space) = laptop_with_notes(&hub);
    let copy = laptop.ok(&["files", &space])[0]["path"].clone();
    fs::remove_file(copy.as_str().unwrap()).unwrap();
    let output = hub.run(&["files", &space, "--path"]);
    let shown = printed(&output).to_string();
    assert!(!output.status.success(), "{shown}");
    assert!(shown.contains("could not fetch notes.md"), "{shown}");
}

#[test]
fn copying_writes_another_machines_files_and_keeps_what_exists_there() {
    let hub = machine(true, "app");
    let (_laptop, space) = laptop_with_notes(&hub);
    let directory = hub.root.path().join("copies");
    fs::create_dir(&directory).unwrap();
    let dir = directory.to_str().unwrap();
    let written = hub.ok(&["files", "cp", &space, "notes.md", "--dir", dir]);
    let copy = directory.join("notes.md");
    assert_eq!(written, serde_json::json!([copy]));
    assert_eq!(fs::read_to_string(&copy).unwrap(), "plan");
    fs::write(&copy, "mine").unwrap();
    let output = hub.run(&["files", "cp", &space, "--dir", dir]);
    let shown = printed(&output).to_string();
    assert!(!output.status.success(), "{shown}");
    assert_eq!(fs::read_to_string(&copy).unwrap(), "mine");
    hub.ok(&["files", "cp", &space, "--dir", dir, "--force"]);
    assert_eq!(fs::read_to_string(&copy).unwrap(), "plan");
}

#[test]
fn adding_from_another_machines_space_keeps_copies_here() {
    let hub = machine(true, "app");
    let (laptop, space) = laptop_with_notes(&hub);
    let own = workspace(&hub, "own");
    wait_for("the laptop to list the hub's space", || {
        let listed = laptop.ok(&["list"]);
        (listed.as_array().unwrap().iter())
            .find(|listed| listed["id"] == own.as_str())
            .cloned()
    });
    let spaces = hub.ok(&["list"]);
    let mut spaces = spaces.as_array().unwrap().iter();
    let number = spaces
        .find(|listed| listed["id"] == space.as_str())
        .unwrap()["number"]
        .to_string();
    let added = hub.ok(&["files", "add", "--from", &number, "--space", &own]);
    assert_eq!(added[0]["name"], "notes.md", "{added}");
    let listed = hub.ok(&["files", &own]);
    let file = &listed[0];
    assert_eq!(file["source"], "added", "{listed}");
    let copy = file["path"].as_str().expect("a copy here");
    assert_eq!(fs::read_to_string(copy).unwrap(), "plan");
}

#[test]
fn adding_files_to_another_machines_space_sends_them_there() {
    let hub = machine(true, "app");
    let (laptop, space) = laptop_with_notes(&hub);
    let own = workspace(&hub, "own");
    let report = hub.root.path().join("report.md");
    fs::write(&report, "findings").unwrap();
    hub.ok(&["files", "add", report.to_str().unwrap(), "--space", &own]);
    let adding = [
        "files",
        "add",
        "--from",
        &own,
        "report.md",
        "--space",
        &space,
    ];
    let added = hub.ok(&adding);
    assert_eq!(added[0]["machine"], "laptop", "{added}");
    hub.ok(&adding);
    let listed = laptop.ok(&["files", &space]);
    let reports: Vec<_> = (listed.as_array().unwrap().iter())
        .filter(|file| file["name"] == "report.md")
        .collect();
    let [report] = reports.as_slice() else {
        panic!("one copy of report.md: {listed}");
    };
    assert_eq!(report["source"], "added", "{listed}");
    let copy = report["path"].as_str().expect("a copy on the laptop");
    assert_eq!(fs::read_to_string(copy).unwrap(), "findings");
}

#[test]
fn adding_a_file_here_to_another_machines_space_uploads_it() {
    let hub = machine(true, "app");
    let (laptop, space) = laptop_with_notes(&hub);
    let report = hub.root.path().join("report.md");
    fs::write(&report, "findings").unwrap();
    let adding = ["files", "add", report.to_str().unwrap(), "--space", &space];
    let added = hub.ok(&adding);
    assert_eq!(added[0]["machine"], "laptop", "{added}");
    hub.ok(&adding);
    let listed = laptop.ok(&["files", &space]);
    let reports: Vec<_> = (listed.as_array().unwrap().iter())
        .filter(|file| file["name"] == "report.md")
        .collect();
    let [report] = reports.as_slice() else {
        panic!("one copy of report.md: {listed}");
    };
    assert_eq!(report["source"], "added", "{listed}");
    let copy = report["path"].as_str().expect("a copy on the laptop");
    assert_eq!(fs::read_to_string(copy).unwrap(), "findings");
}

#[test]
fn an_upload_to_another_machines_space_lists_as_pasted_there() {
    let hub = machine(true, "app");
    let (laptop, space) = laptop_with_notes(&hub);
    let pasted = Upload {
        space: SpaceSelector::id(&space.as_str().into()),
        name: "pasted.png".into(),
        title: None,
        source: UploadSource::Pasted,
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let added = runtime.block_on(upload(&app(&hub), pasted, b"image"));
    let id = added.unwrap()[0].id;
    let listed = laptop.ok(&["files", &space]);
    let file = (listed.as_array().unwrap().iter())
        .find(|file| file["id"] == id)
        .unwrap_or_else(|| panic!("file {id}: {listed}"));
    assert_eq!(file["source"], "pasted", "{listed}");
    let copy = file["path"].as_str().expect("a copy on the laptop");
    assert_eq!(fs::read(copy).unwrap(), b"image");
}

#[test]
fn adding_to_a_space_outside_the_scope_is_refused() {
    let hub = machine(true, "app");
    let (laptop, space) = laptop_with_notes(&hub);
    let own = workspace(&hub, "own");
    let issued = hub.request(serde_json::json!({"issue_scope": {"space": own}}));
    let token = issued["data"].as_str().unwrap();
    let before = laptop.ok(&["files", &space]);
    let method = serde_json::json!({"add_files_from": {"space": own, "to": space}});
    let refused = hub.request_as(method, Some(token));
    assert_eq!(refused["type"], "error", "{refused}");
    assert!(refused.to_string().contains("scope"), "{refused}");
    assert_eq!(laptop.ok(&["files", &space]), before);
}

fn refused_adding(machine: &Base, args: &[&str], opened: &std::path::Path) -> String {
    let picker = format!("#!/bin/sh\ntouch '{}'\ncat >/dev/null\n", opened.display());
    install_test_script(machine.root.path().join("bin/fzf"), picker);
    let mut adding = machine.command();
    adding.args(["files", "add", "--from"]).args(args);
    let options = AnswerOptions {
        terminal_stdout: true,
        ..AnswerOptions::default()
    };
    let (output, transcript) = prompt::answer(&mut adding, "", options);
    assert!(!output.status.success(), "{transcript}");
    transcript
}

#[test]
fn adding_from_a_source_it_cannot_read_opens_no_picker() {
    let hub = machine(true, "app");
    let (_laptop, space) = laptop_with_notes(&hub);
    let opened = hub.root.path().join("picker-opened");
    let unknown = "00000000-0000-0000-0000-00000000beef";
    refused_adding(&hub, &[unknown], &opened);
    let shown = refused_adding(&hub, &[&space, "missing.md"], &opened);
    assert!(shown.contains("missing.md"), "{shown}");
    assert!(!opened.exists(), "the picker opened");
}

/// A picker that takes its first row, the first file, with the key
/// `SHOAL_TEST_PICK_KEY`, as fzf's `--expect` reports it.
const PICKER: &str = "#!/bin/sh\nrows=$(cat)\nprintf '%s\\n' \"$SHOAL_TEST_PICK_KEY\"\nprintf '%s\\n' \"$rows\" | head -n 1\n";

fn picked(machine: &Base, space: &str, key: &str) -> String {
    install_test_script(machine.root.path().join("bin/fzf"), PICKER);
    let mut files = machine.command();
    files.env("SHOAL_TEST_PICK_KEY", key).args(["files", space]);
    let options = AnswerOptions {
        terminal_stdout: true,
        ..AnswerOptions::default()
    };
    let (output, transcript) = prompt::answer(&mut files, "", options);
    assert!(
        output.status.success(),
        "{}\n{transcript}",
        printed(&output)
    );
    transcript
}

#[test]
fn the_files_picker_prints_and_opens_a_file_another_machine_keeps() {
    let hub = machine(true, "app");
    let (_laptop, space) = laptop_with_notes(&hub);
    let shown = picked(&hub, &space, "");
    assert!(shown.contains("plan"), "{shown}");
    let opened = hub.root.path().join("opened");
    for opener in ["xdg-open", "open"] {
        let script = format!("#!/bin/sh\nprintf '%s' \"$1\" > '{}'\n", opened.display());
        install_test_script(hub.root.path().join("bin").join(opener), script);
    }
    picked(&hub, &space, "ctrl-o");
    // The shell creates the file before `printf` writes the path into it.
    let copy = wait_for("the opener", || {
        fs::read_to_string(&opened)
            .ok()
            .filter(|path| !path.is_empty())
    });
    assert!(copy.contains("/.fetched/"), "{copy}");
    assert_eq!(fs::read_to_string(&copy).unwrap(), "plan");
}
