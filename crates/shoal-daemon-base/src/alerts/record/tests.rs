use super::*;
use shoal_protocol::files::{KeptCopy, SentFile};

/// Alerts as their records keep them: one from a space about a request,
/// with files of each kind, one from the user, and one of each kind that
/// names nothing.
pub(super) fn alerts() -> Vec<Kept> {
    let files = serde_json::json!([
        {"id": 3, "space": "work", "name": "report.md", "title": "Findings",
            "machine": "laptop"},
        {"id": 4, "space": "work", "name": "chart.png", "path": "/state/files/4"},
    ]);
    let named = Kept {
        sender: Sender::Space,
        space_id: Some(SpaceId::from("work")),
        read: true,
        wakes: true,
        for_user: true,
        space: Some(SpaceName::from("work")),
        relayed_files: serde_json::from_value(files).unwrap(),
        ..Kept::seeded(1, SpaceId::ROOT, "Report attached")
            .about("3.1")
            .carrying_final_message()
            .attaching(&["/state/files/5"])
    };
    let each_kind = (AlertKind::ALL.iter().zip(2..)).map(|(&kind, id)| Kept {
        kind,
        ..Kept::seeded(id, SpaceId::ROOT, "Seen")
    });
    let from_user = Kept {
        sender: Sender::User,
        references: shoal_protocol::test_support::references::mentions(),
        ..Kept::seeded(100, SpaceId::ROOT, "Rebase onto main")
    };
    [named, from_user].into_iter().chain(each_kind).collect()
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
    let placed = Placed {
        id: 1,
        seq: 1,
        recipient: None,
        wakes: false,
        for_user: false,
    };
    Kept::of(alert, placed)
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
fn an_alert_says_something_else_with_another_sender_space_text_references_or_file() {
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
            references: shoal_protocol::test_support::references::mentions(),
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
