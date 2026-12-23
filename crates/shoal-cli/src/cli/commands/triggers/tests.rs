use super::*;
use shoal_protocol::triggers::{RunOrigin, SourceKind};

fn status(name: &str, repository: Option<&str>, last_run: Option<TriggerRun>) -> TriggerStatus {
    TriggerStatus {
        name: name.into(),
        repository: repository.map(Into::into),
        source: SourceKind::Timer,
        paused: false,
        next_at: Some(UnixTime::from_seconds(0)),
        last_run,
        pending: Vec::new(),
    }
}

#[test]
fn rows_name_where_each_trigger_is_and_what_its_last_run_did() {
    let repositories = [Repository {
        id: "r1".into(),
        number: 1.into(),
        path: "/work/app".into(),
        source: "/work/app".into(),
        last_used: 0,
        name: Some("app".into()),
        workspaces_dir: "/tmp/shoal/repo".into(),
        contribution: false,
        shared_url: None,
        origin: None,
    }];
    let queued = TriggerRun {
        at: UnixTime::now(),
        origin: RunOrigin::Source,
        outcome: RunOutcome::Queued,
        reason: None,
        space_id: Some("s1".into()),
        queue_entry: None,
        item: None,
    };
    let triggers = [
        status("nightly", None, None),
        status("triage", Some("r1"), Some(queued)),
    ];

    let rows = trigger_rows(&triggers, &repositories, Palette::stdout(true));

    assert!(rows[0].contains("global"), "{rows:?}");
    assert!(rows[1].contains(" app "), "{rows:?}");
    assert!(
        rows[1].ends_with("queued, waiting for space s1"),
        "{rows:?}"
    );
}

#[test]
fn a_sample_request_takes_the_payload_file_and_name_value_headers() {
    let temp = tempfile::tempdir().unwrap();
    let payload = temp.path().join("issue.json");
    std::fs::write(&payload, "{\"issue\":{}}").unwrap();

    let headers = ["X-Forgejo-Event=issues".to_owned(), "X-Empty=".to_owned()];
    let sample = sample_request(Some(&payload), &headers).unwrap().unwrap();

    assert_eq!(sample.body, "{\"issue\":{}}");
    assert_eq!(
        sample.headers,
        [
            ("X-Forgejo-Event".to_owned(), "issues".to_owned()),
            ("X-Empty".to_owned(), String::new())
        ]
    );
    assert!(sample_request(None, &[]).unwrap().is_none());
    assert!(sample_request(None, &["X-Forgejo-Event: issues".to_owned()]).is_err());
}

#[test]
fn an_unowned_issue_trigger_lists_each_issue_it_waits_to_fire_for() {
    let issue = |number: u64, due: i64| PendingIssue {
        url: format!("https://forge.example/team/repo/issues/{number}")
            .parse()
            .unwrap(),
        unowned_since: UnixTime::from_seconds(0),
        due_at: UnixTime::from_seconds(due),
    };
    let fix = TriggerStatus {
        source: SourceKind::UnownedIssue,
        next_at: None,
        pending: vec![issue(12, 600), issue(14, 1200)],
        ..status("fix-main", None, None)
    };
    let triggers = [fix, status("nightly", None, None)];

    let rows = trigger_rows(&triggers, &[], Palette::stdout(true));

    assert_eq!(rows.len(), 4, "{rows:?}");
    assert!(rows[0].starts_with("fix-main"), "{rows:?}");
    let fires = UnixTime::from_seconds(600).local_minutes();
    assert!(
        rows[1].contains("i12") && rows[1].ends_with(&fires),
        "{rows:?}"
    );
    assert!(rows[2].contains("i14"), "{rows:?}");
    assert!(rows[3].starts_with("nightly"), "{rows:?}");
}

#[test]
fn each_firing_names_the_item_it_fired_for() {
    let run = TriggerRun {
        at: UnixTime::now(),
        origin: RunOrigin::Manual,
        outcome: RunOutcome::Started,
        reason: None,
        space_id: Some("s1".into()),
        queue_entry: None,
        item: Some("https://forge.example/team/repo/issues/12".parse().unwrap()),
    };
    let dropped = Fired::Dropped {
        condition: "issue.title".into(),
        item: None,
    };

    assert_eq!(
        fired_text("fix-main", &Fired::Ran { run }),
        "Trigger fix-main, https://forge.example/team/repo/issues/12: started space s1"
    );
    assert!(fired_text("fix-main", &dropped).starts_with("Trigger fix-main: its filter"));
}
