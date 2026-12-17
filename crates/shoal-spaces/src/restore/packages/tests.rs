/// The manifest of a copy of chat `plan`, whose sessions are newer than its
/// files when `earlier_files`.
fn chat_copy(earlier_files: bool) -> crate::transfer::Manifest {
    serde_json::from_value(serde_json::json!({
        "remote_url": "https://forge.test/o/r",
        "record": {
            "workspace_id": "c1",
            "repository_id": "r1",
            "name": "plan",
            "links": {"issues": [], "prs": [], "opened": [], "related": []},
            "cause": "manual",
            "parent": shoal_protocol::model::SpaceRef::root(),
            "removed_at": 1,
            "expires_at": 2,
            "mode": "chat",
        },
        "copy": {"earlier_files": earlier_files},
    }))
    .unwrap()
}
#[test]
fn a_copy_never_continues_the_original_sessions() {
    let refused =
        crate::restore::packages::copy_warnings(&chat_copy(false), Some(true)).unwrap_err();
    assert!(
        format!("{refused:#}").contains("--keep-sessions"),
        "{refused:#}"
    );
    assert!(crate::restore::packages::copy_warnings(&chat_copy(false), Some(false)).is_ok());
    let warned = crate::restore::packages::copy_warnings(&chat_copy(true), None).unwrap();
    assert_eq!(warned.len(), 1);
    assert!(
        crate::restore::packages::copy_warnings(&chat_copy(false), None)
            .unwrap()
            .is_empty()
    );
}

/// A file of session `ses_1` of the packaged space `space`.
fn imported_file(space: &str, contents: &str) -> crate::transfer::ImportedSessionFile {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    std::io::Write::write_all(&mut file, contents.as_bytes()).unwrap();
    crate::transfer::ImportedSessionFile {
        space: space.into(),
        file: shoal_protocol::transcripts::SessionFile {
            agent: "mock".into(),
            session: "ses_1".into(),
            path: "ses_1.jsonl".into(),
            size: contents.len() as u64,
        },
        contents: file,
    }
}

#[test]
fn a_space_imports_only_its_own_files_of_a_session_id_another_space_shares() {
    let mut record = chat_copy(false).space.record;
    record.last_sessions = vec![crate::execution::recovery::LastSession {
        narrowing: Default::default(),
        mode: "chat".into(),
        model: Default::default(),
        turn: None,
        execution: "e1".into(),
        agent: "mock".into(),
        session: Some("ses_1".into()),
        moved: false,
        copied: None,
        origin: None,
        stop: None,
        converted: false,
        handoff: None,
    }];
    let parts = crate::transfer::Parts {
        sessions: vec![imported_file("c2", "other\n"), imported_file("c1", "own\n")],
        bundles: Default::default(),
    };

    let files = crate::restore::packages::session_files(&parts, &record);

    let contents: Vec<_> = (files.iter())
        .map(|carried| std::fs::read_to_string(&carried.contents).unwrap())
        .collect();
    assert_eq!(contents, ["own\n"]);
}
