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

#[test]
fn a_hub_and_member_start_with_broken_shared_config_and_stay_connected() -> anyhow::Result<()> {
    use super::support::fixture::home;
    let broken =
        "[machine.agents.claude]\nskill_dir = '~/skills'\n[cleanup.auto]\nidle_minutes = 30\n";
    let start = |hub| -> anyhow::Result<Base> {
        let root = home();
        let path = root.path().join(".config/shoal/shared.toml");
        fs::create_dir_all(
            path.parent()
                .ok_or_else(|| anyhow::anyhow!("shared config has no parent"))?,
        )?;
        fs::write(path, broken)?;
        let config = if hub {
            "[machine.hub]\nenabled = true\nlisten = '127.0.0.1:0'\n"
        } else {
            ""
        };
        Ok(Base::start(root, config, "app", &[]))
    };
    let hub = start(true)?;
    let member = start(false)?;
    join(&member, &hub, "member");
    for machine in [&hub, &member] {
        let alerts = machine.ok(&["alert", "list", "--keep-unread"]);
        let alerts = alerts
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("alerts are not an array: {alerts}"))?;
        assert!(
            alerts.iter().any(|alert| alert["kind"] == "config_ignored"
                && alert["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("agents.profiles"))),
            "{alerts:?}"
        );
        assert_eq!(
            fs::read_to_string(shared(machine, "shared/config.toml"))?,
            broken
        );
        let config = machine.ok(&[
            "config",
            "show",
            "--repo",
            machine
                .repo
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("repository path is not UTF-8"))?,
        ]);
        let entries = config
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("config is not an array: {config}"))?;
        assert!(
            entries
                .iter()
                .any(|entry| entry["key"] == "cleanup.auto.idle_minutes" && entry["value"] == 30),
            "{entries:?}"
        );
    }
    let fixed = "[cleanup.auto]\nidle_minutes = 45\n";
    write(&hub, "shared/config.toml", fixed);
    hub.ok(&["config", "reload"]);
    reads(&member, "shared/config.toml", fixed);
    wait_for("the member to stay connected after repair", || {
        (member.ok(&["status"])["daemon"]["hub"]["connected"] == true).then_some(())
    });
    Ok(())
}
