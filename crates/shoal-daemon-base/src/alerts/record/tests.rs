use super::*;
use shoal_protocol::files::{KeptCopy, SentFile};

/// Alerts as their rows keep them: one naming a space and a request with
/// files another machine keeps, and one of each kind that names nothing.
pub(super) fn alerts() -> Vec<StoredAlert> {
    let files = serde_json::json!([
        {"id": 3, "space": "work", "name": "report.md", "title": "Findings",
            "machine": "laptop"},
        {"id": 4, "space": "work", "name": "chart.png", "path": "/state/files/4"},
    ]);
    let named = StoredAlert {
        kind: AlertKind::Message,
        space: Some(SpaceName::from("work")),
        subject: Some("3.1".into()),
        message: "Report attached".into(),
        relayed_files: serde_json::from_value(files).unwrap(),
    };
    let each_kind = AlertKind::ALL.iter().map(|&kind| StoredAlert {
        kind,
        space: None,
        subject: None,
        message: "Seen".into(),
        relayed_files: Vec::new(),
    });
    std::iter::once(named).chain(each_kind).collect()
}

/// An alert from the space `work` that a file another machine keeps
/// carries.
fn from_work() -> NewAlert {
    let file = SentFile {
        id: 4,
        space: SpaceId::from("work"),
        name: "plan.md".into(),
        title: None,
        copy: KeptCopy::Elsewhere {
            machine: "desk".into(),
        },
    };
    NewAlert {
        sender: Sender::Space,
        about: About {
            name: Some(SpaceName::from("work")),
            id: Some(SpaceId::from("work")),
            subject: Some("3.1".into()),
        },
        relayed: vec![file],
        ..NewAlert::shoal(AlertKind::Message, About::default(), "done".into())
    }
}

fn kept(alert: &NewAlert) -> Kept {
    Kept {
        id: 1,
        sender: alert.sender,
        space_id: alert.about.id.clone(),
        wakes: false,
        for_user: false,
        record: StoredAlert::of(alert).into_inner(),
    }
}

#[test]
fn an_alert_says_what_another_says_whatever_request_each_asks_about() {
    let alert = from_work();
    let other_request = NewAlert {
        about: About {
            subject: None,
            ..alert.about.clone()
        },
        ..alert.clone()
    };
    assert!(kept(&alert).says(&other_request));
}

#[test]
fn an_alert_says_something_else_with_another_sender_space_text_or_file() {
    let alert = from_work();
    let others = [
        NewAlert {
            sender: Sender::Shoal,
            ..alert.clone()
        },
        NewAlert {
            about: About::named(alert.about.name.as_ref()),
            ..alert.clone()
        },
        NewAlert {
            message: "not done".into(),
            ..alert.clone()
        },
        NewAlert {
            relayed: Vec::new(),
            ..alert.clone()
        },
    ];
    for other in others {
        assert!(!kept(&alert).says(&other), "{other:?}");
    }
}
