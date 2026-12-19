use crate::time::UnixTime;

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
