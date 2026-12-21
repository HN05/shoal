use super::*;

fn files() -> Vec<StoredSpaceFile> {
    let sources = [
        "message", "added", "result", "alert", "thread", "handoff", "pasted",
    ];
    let mut files: Vec<StoredSpaceFile> = (sources.iter())
        .map(|source| {
            serde_json::from_value(serde_json::json!({
                "space": "work", "source": source, "name": "notes.md", "bytes": 12,
                "created_at": 1,
            }))
            .unwrap()
        })
        .collect();
    files[1].title = Some("Notes".to_owned());
    files
}

fn attachers() -> Vec<StoredAttacher> {
    serde_json::from_value(serde_json::json!([
        {"kind": "user"},
        {"kind": "agent", "agent": "claude", "execution": "run-1", "session": "s1"},
        {"kind": "agent", "agent": "codex", "execution": "run-2"},
    ]))
    .unwrap()
}

fn session_copies() -> Vec<StoredSessionCopy> {
    serde_json::from_value(serde_json::json!([
        {"agent": "claude", "session": "s1", "integration": "claude",
            "file": "/sessions/s1.jsonl", "transcript": true},
        {"agent": "codex", "session": "s2", "integration": "codex",
            "file": "/sessions/s2/agent.jsonl"},
        {"agent": "other", "session": "s3", "integration": "none", "file": "/sessions/s3"},
        {"agent": "opencode", "session": "s4", "integration": "acp",
            "file": "/sessions/s4.jsonl"},
    ]))
    .unwrap()
}

pub(super) fn rows() -> Vec<SpaceFileRow> {
    let attachers = attachers();
    let sessions = session_copies();
    (files().into_iter().enumerate())
        .map(|(n, record)| SpaceFileRow {
            id: n as i64 + 1,
            space_id: SpaceId::from(format!("space-{}", n % 2).as_str()),
            parent_id: SpaceId::root(),
            repository_id: (n % 2 == 0).then(|| RepositoryId::from("repo")),
            root_dir: (n % 2 == 1).then(|| PathBuf::from("/root")),
            path: PathBuf::from(format!("/files/{n}/notes.md")),
            attached_by: attachers[n % attachers.len()].clone(),
            session: sessions.get(n).cloned(),
            record,
        })
        .collect()
}

pub(super) fn removed() -> Vec<RemovedFiles> {
    vec![RemovedFiles {
        space_id: SpaceId::from("gone"),
        expires_at: UnixTime::from_seconds(60),
    }]
}
