use super::*;
use shoal_protocol::approvals::GateVerdict;

#[tokio::test]
async fn sessions_replace_each_other_and_denials_leave_failures_out() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("state.sqlite3");
    let store = shoal_store::test_support::unsynced_store_with(path, crate::stand_in::TESTED)
        .await
        .unwrap();
    store
        .write(|tx| {
            let space = SpaceId::from("space");
            shoal_store::test_support::seeds::bare_space(tx, &space)?;
            let session = |id: &str| Session {
                agent: Agent::unchecked("claude".into()),
                rules: Rules::of(&GateRules::default()),
                session: AgentSessionId::from(id.to_owned()),
                seen: Some("a1".into()),
            };
            let now = UnixTime::now();
            save_session(tx, &space, "change", &session("s1"), now);
            save_session(tx, &space, "change", &session("s2"), now);
            let state = tx.state();
            assert_eq!(
                super::session(&state, &space, "change"),
                Some(session("s2"))
            );
            assert_eq!(super::session(&state, &space, "issues"), None);
            for (verdict, reason) in [
                (GateVerdict::Deny, "first"),
                (GateVerdict::Failed, "timed out"),
                (GateVerdict::Deny, "second"),
            ] {
                record_verdict(tx, &space, "push a1", verdict, reason, now);
            }
            record_verdict(tx, &space, "push b2", GateVerdict::Deny, "other", now);
            let state = tx.state();
            assert_eq!(denials(&state, &space, "push a1"), (2, "second".into()));
            assert_eq!(denials(&state, &space, "push c3"), (0, String::new()));
            Ok(())
        })
        .await
        .unwrap();
}

pub(super) fn sessions() -> Vec<StoredSession> {
    let sessions = serde_json::json!([
        {
            "space_id": "work", "subject": "subject-0",
            "agent": "claude", "session": "session-0", "seen": "a1", "updated_at": 1,
            "rules": {
                "instructions": ["Allow pushes to topic branches"],
                "escalate": ["A force push"],
            },
        },
        {
            "space_id": "work", "subject": "subject-1",
            "agent": "claude", "session": "session-1", "seen": null, "updated_at": 1,
            "rules": {"instructions": [], "escalate": []},
        },
    ]);
    serde_json::from_value(sessions).unwrap()
}

pub(super) fn verdicts() -> Vec<StoredVerdict> {
    let verdicts = [
        (GateVerdict::Deny, "push a1", "A force push needs the user"),
        (GateVerdict::Allow, "push a1", "A topic branch"),
        (GateVerdict::Escalate, "merge b2", "A merge needs the user"),
        (GateVerdict::Failed, "merge b2", "timed out"),
    ];
    (verdicts.into_iter().zip(1..))
        .map(|((verdict, action, reason), id)| StoredVerdict {
            id,
            space_id: SpaceId::from("work"),
            action: action.into(),
            verdict,
            reason: reason.into(),
            created_at: UnixTime::from_seconds(1),
        })
        .collect()
}
