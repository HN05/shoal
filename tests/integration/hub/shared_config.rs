use std::{fs, path::PathBuf};

use super::{
    directory::{join, machine},
    support::{fixture::Base, wait::wait_for},
};

fn shared(machine: &Base, name: &str) -> PathBuf {
    machine.root.path().join(".config/shoal").join(name)
}

fn write(machine: &Base, name: &str, text: &str) {
    let path = shared(machine, name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn reads(machine: &Base, name: &str, text: &str) {
    wait_for(&format!("{name} to read {text:?}"), || {
        let read = fs::read_to_string(shared(machine, name)).ok();
        (read.as_deref() == Some(text)).then_some(())
    });
}

fn assert_backup_alert(machine: &Base, name: &str) {
    let backup = shared(machine, name);
    let message = wait_for("the shared_file_kept alert", || {
        let alerts = machine.ok(&["alert", "list", "--unread"]);
        let kept: Vec<_> = (alerts.as_array().unwrap().iter())
            .filter(|alert| alert["kind"] == "shared_file_kept")
            .collect();
        match kept.as_slice() {
            [] => None,
            [alert] => Some(alert["message"].as_str().unwrap().to_owned()),
            _ => panic!("{alerts}"),
        }
    });
    assert!(message.contains(backup.to_str().unwrap()), "{message}");
}

const IDLE_30: &str = "[cleanup.auto]\nidle_minutes = 30\n";

#[test]
fn an_edit_on_one_machine_reaches_every_other_and_a_replaced_edit_stays_as_a_backup() {
    let hub = machine(true, "app");
    let desk = machine(false, "app");
    let laptop = machine(false, "app");
    join(&desk, &hub, "desk");
    write(&desk, "shared/config.toml", IDLE_30);
    write(&desk, "shared/modes/triage.md", "Review it.\n");
    desk.ok(&["config", "reload"]);
    reads(&hub, "shared/modes/triage.md", "Review it.\n");
    reads(&hub, "shared/config.toml", IDLE_30);
    let own = "[cleanup.auto]\nidle_minutes = 45\n";
    write(&laptop, "shared/config.toml", own);
    join(&laptop, &hub, "laptop");
    reads(&laptop, "shared/config.toml", IDLE_30);
    reads(&laptop, "shared/modes/triage.md", "Review it.\n");
    reads(&laptop, "shared/config.toml.backup", own);
    assert_backup_alert(&laptop, "shared/config.toml.backup");
    hub.ok(&[
        "config",
        "set",
        "--shared",
        "cleanup.auto.idle_minutes",
        "50",
    ]);
    let edited = fs::read_to_string(shared(&hub, "shared/config.toml")).unwrap();
    reads(&desk, "shared/config.toml", &edited);
    reads(&laptop, "shared/config.toml", &edited);
}

#[test]
fn an_edit_made_offline_goes_once_the_link_opens() {
    let hub = machine(true, "app");
    let mut laptop = machine(false, "app");
    join(&laptop, &hub, "laptop");
    hub.ok(&[
        "config",
        "set",
        "--shared",
        "cleanup.auto.idle_minutes",
        "30",
    ]);
    let agreed = fs::read_to_string(shared(&hub, "shared/config.toml")).unwrap();
    reads(&laptop, "shared/config.toml", &agreed);
    laptop.ok(&["daemon", "stop"]);
    let offline = "[cleanup.auto]\nidle_minutes = 45\n";
    let previous = shared(&laptop, "shared.toml");
    fs::rename(shared(&laptop, "shared/config.toml"), &previous).unwrap();
    fs::write(&previous, offline).unwrap();
    write(&hub, "shared/rules/tests.md", "Test it.\n");
    hub.ok(&["config", "reload"]);
    laptop.restart();
    reads(&hub, "shared/config.toml", offline);
    reads(&laptop, "shared/config.toml", offline);
    assert!(!previous.exists());
    reads(&laptop, "shared/rules/tests.md", "Test it.\n");
    assert!(!shared(&laptop, "shared/config.toml.backup").exists());
}
