use crate::time::UnixTime;
use shoal_protocol::alerts::{AlertRecipient, TakenBack, Withdrawn};

#[test]
fn terminal_notification_is_one_osc_9_sequence_without_control_characters() {
    let notification = shoal_protocol::alerts::Alert {
        id: 1,
        seq: 1,
        created_at: UnixTime::from_seconds(0),
        sender: shoal_protocol::alerts::Sender::Shoal,
        recipient: None,
        space: Some("fix-login".into()),
        space_id: None,
        number: None,
        kind: shoal_protocol::alerts::AlertKind::AgentExited,
        message: "claude exited\x07 with code 0\n".into(),
        references: Vec::new(),
        read: false,
        files: Vec::new(),
        machine: None,
    };
    assert_eq!(
        super::terminal_notification(&notification),
        "\x1b]9;Shoal fix-login: claude exited with code 0\x07"
    );
}

#[test]
fn listed_alerts_name_the_files_sent_with_them() {
    let notification = shoal_protocol::alerts::Alert {
        id: 1,
        seq: 1,
        created_at: UnixTime::from_seconds(0),
        sender: shoal_protocol::alerts::Sender::Shoal,
        recipient: None,
        space: Some("fix-login".into()),
        space_id: None,
        number: None,
        kind: shoal_protocol::alerts::AlertKind::Message,
        message: "Which layout?".into(),
        references: Vec::new(),
        read: false,
        files: vec![shoal_protocol::files::SentFile {
            id: 3,
            space: "w".into(),
            name: "a.png".into(),
            title: None,
            copy: shoal_protocol::files::KeptCopy::Here {
                path: "/shoal/repo/.attachments/results/w/a.png".into(),
            },
        }],
        machine: None,
    };
    assert_eq!(
        super::with_files("row", &notification),
        "row\n  Attached file: /shoal/repo/.attachments/results/w/a.png"
    );
}

#[test]
fn another_machine_s_alert_names_that_machine() {
    let notification = shoal_protocol::alerts::Alert {
        id: 1,
        seq: 1,
        created_at: UnixTime::from_seconds(0),
        sender: shoal_protocol::alerts::Sender::Shoal,
        recipient: None,
        space: Some("fix-login".into()),
        space_id: None,
        number: None,
        kind: shoal_protocol::alerts::AlertKind::AgentExited,
        message: "claude exited".into(),
        references: Vec::new(),
        read: false,
        files: Vec::new(),
        machine: Some(shoal_protocol::hub::Machine {
            id: "m".to_owned().into(),
            name: "desk".into(),
        }),
    };
    assert_eq!(
        super::terminal_notification(&notification),
        "\x1b]9;Shoal fix-login on desk: claude exited\x07"
    );
}

fn space(number: u32, name: &str) -> AlertRecipient {
    AlertRecipient {
        number: Some(number.into()),
        id: name.into(),
        name: Some(name.into()),
    }
}

fn desk() -> shoal_protocol::hub::Machine {
    shoal_protocol::hub::Machine {
        id: "m".to_owned().into(),
        name: "desk".into(),
    }
}

fn withdrawn(taken: TakenBack) -> Withdrawn {
    Withdrawn {
        id: 7,
        message: "Rebase onto main".into(),
        taken,
        waiting: Vec::new(),
        unreached: Vec::new(),
    }
}

#[test]
fn a_withdrawal_from_one_recipient_is_one_line() {
    let from_user = TakenBack {
        user: true,
        ..TakenBack::default()
    };
    let from_space = TakenBack {
        spaces: vec![space(3, "fix-login")],
        ..TakenBack::default()
    };
    for taken in [from_user, from_space] {
        assert_eq!(
            super::withdrawal(&withdrawn(taken)),
            ["Withdrew alert a7: Rebase onto main"]
        );
    }
}

#[test]
fn a_withdrawal_from_a_set_names_who_keeps_it_and_which_machines_are_left() {
    let result = Withdrawn {
        waiting: vec![desk()],
        ..withdrawn(TakenBack {
            spaces: vec![space(3, "fix-login")],
            read_by: vec![space(4, "fix-logout")],
            user: false,
        })
    };
    assert_eq!(
        super::withdrawal(&result),
        [
            "Withdrew alert a7: Rebase onto main",
            "Taken back from:",
            "  s3 fix-login",
            "Already read in:",
            "  s4 fix-logout",
            "desk is offline and withdraws it once it connects.",
        ]
    );
}

#[test]
fn a_withdrawal_no_machine_took_says_the_alert_stays() {
    let unreached = shoal_protocol::alerts::UnreachedMachine {
        machine: desk(),
        error: "the hub did not answer".into(),
    };
    let result = Withdrawn {
        unreached: vec![unreached],
        ..withdrawn(TakenBack::default())
    };
    assert_eq!(
        super::withdrawal(&result),
        [
            "Alert a7 not withdrawn: Rebase onto main",
            "Not withdrawn on desk: the hub did not answer",
        ]
    );
}
